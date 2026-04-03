use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use symphonia::core::{io::MediaSource, units::Time};
use tokio::sync::mpsc::error::TryRecvError;
use tracing::info;

pub struct Settings {
    pub playback_speed: f32,
    pub reverse: bool,
}

pub enum StreamCommand {
    Play,
    Pause,
    Seek(f32),
}

#[derive(Debug)]
pub enum PlaybackState {
    Paused {
        position: f32,
    },
    Playing {
        start_position: f32,
        started_at: tokio::time::Instant,
    },
}

pub enum AudioMessage {
    Play {
        samples: Vec<f32>,
        sender: tokio::sync::oneshot::Sender<anyhow::Result<()>>,
    },
    PlayStream {
        stream: Box<dyn MediaSource>,
        settings: Settings,
        start_ms: f32,
        duration_ms: f32,
        sender: tokio::sync::oneshot::Sender<anyhow::Result<()>>,
    },
    StartStream {
        stream: Box<dyn MediaSource>,
        commands: tokio::sync::mpsc::UnboundedReceiver<StreamCommand>,
        events: tokio::sync::mpsc::UnboundedSender<PlaybackState>,
    },
    Pause,
}

pub struct AudioBackend {
    device: cpal::Device,
    config: cpal::StreamConfig,
    playing: Arc<AtomicBool>,
    receiver: std::sync::mpsc::Receiver<AudioMessage>,
}

/// Cubic interpolation
/// Given Y values at X of {-1, 0, 1, 2}
/// And value of X to interpolate at
fn cubic_interpolate(values: [f32; 4], x: f32) -> f32 {
    let [a, b, c, d] = values;

    let a3 = -a / 6.0 + b / 2.0 - c / 2.0 + d / 6.0;
    let a2 = a / 2.0 - b + c / 2.0;
    let a1 = -a / 3.0 - b / 2.0 + c - d / 6.0;
    let a0 = b;

    // Horner's rule
    a3.mul_add(x, a2).mul_add(x, a1).mul_add(x, a0)
}

/// Samples are 2 channels interleaved with sample rate of 44100 hz
pub fn resample(samples: &[f32], target_sample_rate: usize) -> Vec<f32> {
    let out_length =
        (samples.len() as f32 * target_sample_rate as f32 / 44100.0 / 2.0).floor() as usize;

    let ratio = 44100.0 / target_sample_rate as f32;

    let get = |i: isize, channel| {
        samples
            .get((i * 2 + channel) as usize)
            .copied()
            .unwrap_or(0.0)
    };

    let mut res = Vec::with_capacity(out_length * 2);
    for out_idx in 0..out_length {
        for ch in 0..2 {
            let pos = out_idx as f32 * ratio;
            let idx = pos.floor() as isize;
            let values = [
                get(idx - 1, ch),
                get(idx, ch),
                get(idx + 1, ch),
                get(idx + 2, ch),
            ];
            res.push(cubic_interpolate(values, pos.fract()));
        }
    }
    res
}

impl AudioBackend {
    fn process_commands(&mut self) -> anyhow::Result<()> {
        while let Ok(message) = self.receiver.recv() {
            self.process_command(message)?;
        }
        Ok(())
    }

    fn process_command(&mut self, message: AudioMessage) -> anyhow::Result<()> {
        match message {
            AudioMessage::Pause => {}
            AudioMessage::Play { samples, sender } => {
                self.play_buffer(
                    samples,
                    Settings {
                        playback_speed: 1.0,
                        reverse: false,
                    },
                    sender,
                )?;
            }
            AudioMessage::PlayStream {
                stream,
                settings,
                start_ms,
                duration_ms,
                sender,
            } => {
                let buffer = decode_sound_range(stream, start_ms, duration_ms)?;
                self.play_buffer(buffer, settings, sender)?;
            }
            AudioMessage::StartStream {
                stream,
                commands,
                events,
            } => {
                self.start_streaming(stream, commands, events).unwrap();
            }
        }
        Ok(())
    }

    fn wait_on_pause(&mut self) {
        loop {
            if let Ok(message) = self.receiver.recv_timeout(Duration::from_millis(100)) {
                if let AudioMessage::Pause = message {
                    tracing::warn!("received pause");
                    break;
                }
                self.process_command(message).unwrap();
            } else if !self.playing.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
        }
    }

    fn play_buffer(
        &mut self,
        mut buffer: Vec<f32>,
        settings: Settings,
        sender: tokio::sync::oneshot::Sender<anyhow::Result<()>>,
    ) -> anyhow::Result<()> {
        tracing::info!("Playing {} samples", buffer.len());
        if settings.reverse {
            buffer.reverse();
            for pair in buffer.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
        }
        if self.config.sample_rate != librespot::playback::SAMPLE_RATE
            || settings.playback_speed != 1.0
        {
            buffer = resample(
                &buffer,
                (self.config.sample_rate as f32 / settings.playback_speed) as usize,
            );
        }


        match self.start_playback(buffer) {
            Ok(_stream) => {
                sender.send(Ok(())).ok();
                self.wait_on_pause();
                self.playing
                    .store(false, std::sync::atomic::Ordering::Release);
            }
            Err(e) => {
                sender
                    .send(Err(anyhow::anyhow!("Failed to start playback: {e}")))
                    .ok();
            }
        }
        Ok(())
    }

    fn start_playback(&self, buffer: Vec<f32>) -> anyhow::Result<cpal::Stream> {
        tracing::warn!(len = buffer.len(), "Playing");

        let mut pos = 0;
        let playing = self.playing.clone();
        let stream = self
            .device
            .build_output_stream(
                &self.config,
                move |output: &mut [f32], _info| {
                    for sample_out in output.iter_mut() {
                        *sample_out = *buffer.get(pos).unwrap_or(&0.0);
                        pos += 1;
                    }
                    if pos >= buffer.len() {
                        playing.store(false, std::sync::atomic::Ordering::Release);
                    }
                },
                |err| tracing::error!("Stream error: {}", err),
                None,
            )
            .inspect_err(|e| tracing::error!("CPAL error: {}", e))?;

        stream.play()?;
        self.playing
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(stream)
    }

    fn start_streaming(
        &self,
        source: Box<dyn MediaSource>,
        mut commands: tokio::sync::mpsc::UnboundedReceiver<StreamCommand>,
        events: tokio::sync::mpsc::UnboundedSender<PlaybackState>,
    ) -> anyhow::Result<()> {
        let mut probed = symphonia::default::get_probe()
            .format(
                &Default::default(),
                symphonia::core::io::MediaSourceStream::new(source, Default::default()),
                &Default::default(),
                &Default::default(),
            )
            .unwrap();

        let track = probed.format.default_track().context("No track")?;
        let track_id = track.id;

        let mut decoder =
            symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
        let mut sample_buf = None;

        let timebase = track.codec_params.time_base.unwrap();
        tracing::debug!("sample rate is {:?}", track.codec_params.sample_rate);

        let buf_len_ms = 300;
        let rb = ringbuf::HeapRb::<f32>::new(
            buf_len_ms
                * track.codec_params.sample_rate.unwrap() as usize
                * track.codec_params.channels.unwrap().count()
                / 1000,
        );
        let (mut tx, mut rx) = rb.split();

        let playing = Arc::new(AtomicBool::new(false));
        let playing_cpal = Arc::clone(&playing);
        let stream = self
            .device
            .build_output_stream(
                &self.config,
                move |output: &mut [f32], _info| {
                    tracing::debug!("cpal output buffer size {}", output.len());
                    let cnt = rx.pop_slice(output);
                    if cnt < output.len() {
                        output[cnt..].fill(0.0);
                        if playing_cpal.load(std::sync::atomic::Ordering::Acquire) {
                            tracing::warn!("Cpal buffer underrun");
                        } else {
                            // tracing::info!("Cpal buffer underrun (not playing)");
                        }
                    }
                },
                |err| tracing::error!("Stream error: {}", err),
                None,
            )
            .inspect_err(|e| tracing::error!("CPAL error: {}", e))?;
        stream.play()?;

        let mut last_packet_end = 0.0;
        let mut should_report_playback_start = true;
        loop {
            match commands.try_recv() {
                Ok(command) => match command {
                    StreamCommand::Play => {
                        playing.store(true, std::sync::atomic::Ordering::Release);
                        should_report_playback_start = true;
                    }
                    StreamCommand::Pause => {
                        playing.store(false, std::sync::atomic::Ordering::Release);
                        let _ = events.send(PlaybackState::Paused {
                            position: last_packet_end,
                        });
                    }
                    StreamCommand::Seek(time) => {
                        tracing::debug!("seeking to {}", time);
                        probed.format.seek(
                            symphonia::core::formats::SeekMode::Accurate,
                            symphonia::core::formats::SeekTo::Time {
                                time: Time::from(time),
                                track_id: Some(track_id),
                            },
                        )?;
                        if playing.load(std::sync::atomic::Ordering::Acquire) {
                            should_report_playback_start = true;
                        } else {
                            let _ = events.send(PlaybackState::Paused { position: time });
                        }
                    }
                },
                Err(TryRecvError::Empty) => {
                    if !playing.load(std::sync::atomic::Ordering::Acquire) {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    } else {
                        match probed.format.next_packet() {
                            Ok(packet) => {
                                if packet.track_id() != track_id {
                                    continue;
                                }
                                let packet_ts = timebase.calc_time(packet.ts);
                                let end = timebase.calc_time(packet.ts + packet.dur);
                                last_packet_end = end.seconds as f32 + end.frac as f32;
                                if should_report_playback_start {
                                    let _ = events.send(PlaybackState::Playing {
                                        start_position: packet_ts.seconds as f32
                                            + packet_ts.frac as f32,
                                        started_at: tokio::time::Instant::now(),
                                    });
                                    should_report_playback_start = false;
                                }

                                tracing::debug!(
                                    "decoding packet at {}-{} ({} {})",
                                    packet.ts,
                                    packet.ts + packet.dur,
                                    packet_ts.seconds,
                                    packet_ts.frac,
                                );

                                match decoder.decode(&packet) {
                                    Ok(audio_buf) => {
                                        let n_frames = audio_buf.frames();
                                        let n_channels = audio_buf.spec().channels.count();
                                        tracing::debug!(
                                            "decoded packet with {} frames {} channels",
                                            n_frames,
                                            n_channels
                                        );
                                        if sample_buf.is_none() {
                                            let spec = *audio_buf.spec();

                                            let duration = audio_buf.capacity() as u64;

                                            sample_buf = Some(
                                                symphonia::core::audio::SampleBuffer::<f32>::new(
                                                    duration, spec,
                                                ),
                                            );
                                        }

                                        if let Some(buf) = &mut sample_buf {
                                            buf.copy_interleaved_ref(audio_buf);
                                            let samples = resample(
                                                buf.samples(),
                                                self.config.sample_rate as usize,
                                            );
                                            let mut samples = samples.as_slice();
                                            loop {
                                                let cnt = tx.push_slice(samples);
                                                if cnt < samples.len() {
                                                    samples = &samples[cnt..];
                                                    tracing::debug!(
                                                        "pushed {} samples, ring buffer size is {}",
                                                        cnt,
                                                        tx.occupied_len()
                                                    );
                                                    std::thread::sleep(
                                                        std::time::Duration::from_millis(10),
                                                    );
                                                } else {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                    Err(symphonia::core::errors::Error::DecodeError(err)) => {
                                        tracing::warn!("decode error: {}", err);
                                    }
                                    Err(e) => {
                                        tracing::error!(?e, "symphonia error");
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                if let symphonia::core::errors::Error::IoError(ref e) = e
                                    && e.kind() == std::io::ErrorKind::UnexpectedEof
                                {
                                    playing.store(false, std::sync::atomic::Ordering::Release);
                                    tracing::debug!("Reached the end of the song");
                                    let _ = events.send(PlaybackState::Paused {
                                        position: last_packet_end,
                                    });
                                } else {
                                    tracing::warn!(?e, "streaming error");
                                }
                            }
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    tracing::warn!("Streaming finished");
                    break;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct AudioThread {
    sender: std::sync::mpsc::SyncSender<AudioMessage>,
}

impl AudioThread {
    pub fn new() -> anyhow::Result<Self> {
        let (device, config) = cpal_device().context("while selecting audio output device")?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(4);

        std::thread::Builder::new()
            .name(String::from("audio"))
            .spawn(move || {
                let mut backend = AudioBackend {
                    device,
                    config,
                    receiver,
                    playing: Arc::new(AtomicBool::new(false)),
                };

                backend.process_commands().unwrap();
                tracing::info!("Audio thread is closed");
            })?;

        Ok(Self { sender })
    }


    pub fn pause(&self) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::Pause)?;
        Ok(())
    }


    pub async fn play(&self, samples: Vec<f32>) -> anyhow::Result<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.sender.send(AudioMessage::Play {
            samples,
            sender: tx,
        })?;
        rx.await??;
        Ok(())
    }

    pub async fn play_stream(
        &self,
        stream: Box<dyn MediaSource>,
        settings: Settings,
        start_ms: f32,
        duration_ms: f32,
    ) -> anyhow::Result<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.sender.send(AudioMessage::PlayStream {
            stream,
            settings,
            start_ms,
            duration_ms,
            sender: tx,
        })?;
        rx.await??;
        Ok(())
    }

    pub fn start_stream(
        &self,
        stream: Box<dyn MediaSource>,
    ) -> anyhow::Result<(
        tokio::sync::mpsc::UnboundedSender<StreamCommand>,
        tokio::sync::mpsc::UnboundedReceiver<PlaybackState>,
    )> {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel::<StreamCommand>();
        let (event_tx, event_rx) = tokio::sync::mpsc::unbounded_channel();
        self.sender.send(AudioMessage::StartStream {
            stream,
            commands: cmd_rx,
            events: event_tx,
        })?;
        Ok((cmd_tx, event_rx))
    }

    pub async fn play_buzz(&mut self) -> anyhow::Result<()> {
        let source = std::fs::File::open("media/buzz.wav").context("while opening buzz file")?;
        let buffer = crate::audio::decode_sound(Box::new(source))?;

        self.play(buffer).await?;
        Ok(())
    }
}

fn cpal_device() -> anyhow::Result<(cpal::Device, cpal::StreamConfig)> {
    let host = cpal::default_host();

    let device = host
        .default_output_device()
        .context("No output device is available")?;
    let config = device
        .supported_output_configs()
        .expect("sad :(")
        .filter(|c| c.channels() == 2)
        .filter_map(|c| c.try_with_sample_rate(librespot::playback::SAMPLE_RATE))
        .next()
        .or_else(|| device.default_output_config().ok())
        .expect("The output device should support default config");

    Ok((device, config.config()))
}

pub fn decode_sound(source: Box<dyn MediaSource>) -> anyhow::Result<Vec<f32>> {
    let mut probed = symphonia::default::get_probe()
        .format(
            &Default::default(),
            symphonia::core::io::MediaSourceStream::new(source, Default::default()),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    let track = probed.format.default_track().context("No track")?;
    let track_id = track.id;

    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    let mut sample_buf = None;
    let mut buffer = Vec::new();

    while let Ok(packet) = probed.format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                if sample_buf.is_none() {
                    let spec = *audio_buf.spec();

                    let duration = audio_buf.capacity() as u64;

                    sample_buf = Some(symphonia::core::audio::SampleBuffer::<f32>::new(
                        duration, spec,
                    ));
                }

                if let Some(buf) = &mut sample_buf {
                    buf.copy_interleaved_ref(audio_buf);
                    buffer.extend_from_slice(buf.samples());
                }
            }
            Err(symphonia::core::errors::Error::DecodeError(_)) => (),
            Err(_) => break,
        }
    }
    Ok(buffer)
}

pub fn decode_sound_range(
    source: Box<dyn MediaSource>,
    start_ms: f32,
    duration_ms: f32,
) -> anyhow::Result<Vec<f32>> {
    tracing::info!("trying to decode sound");
    let mut probed = symphonia::default::get_probe()
        .format(
            &Default::default(),
            symphonia::core::io::MediaSourceStream::new(source, Default::default()),
            &Default::default(),
            &Default::default(),
        )
        .unwrap();

    let track = probed.format.default_track().context("No track")?;
    let track_id = track.id;

    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    let mut sample_buf = None;
    let mut buffer = Vec::new();

    let timebase = track.codec_params.time_base.unwrap();
    info!("timebase is {}", timebase);
    info!("sample rate is {:?}", track.codec_params.sample_rate);
    let start_ts = timebase.calc_timestamp(Time::from(start_ms));
    let end_ts = timebase.calc_timestamp(Time::from(start_ms + duration_ms));

    probed.format.seek(
        symphonia::core::formats::SeekMode::Accurate,
        symphonia::core::formats::SeekTo::TimeStamp {
            ts: start_ts,
            track_id,
        },
    )?;

    while let Ok(packet) = probed.format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        let packet_ts = timebase.calc_time(packet.ts);

        tracing::debug!(
            "decoding packet at {} {} {}",
            packet.ts,
            packet_ts.seconds,
            packet_ts.frac,
        );

        if packet.ts >= end_ts {
            tracing::info!("decoding finished");
            break;
        }

        match decoder.decode(&packet) {
            Ok(audio_buf) => {
                let n_frames = audio_buf.frames();
                let n_channels = audio_buf.spec().channels.count();
                tracing::debug!(
                    "decoded packet with {} frames {} channels",
                    n_frames,
                    n_channels
                );
                if sample_buf.is_none() {
                    let spec = *audio_buf.spec();

                    let duration = audio_buf.capacity() as u64;

                    sample_buf = Some(symphonia::core::audio::SampleBuffer::<f32>::new(
                        duration, spec,
                    ));
                }

                if let Some(buf) = &mut sample_buf {
                    buf.copy_interleaved_ref(audio_buf);
                    let length = if packet.ts + n_frames as u64 > end_ts {
                        (end_ts - packet.ts) as usize * n_channels
                    } else {
                        buf.samples().len()
                    };
                    buffer.extend_from_slice(&buf.samples()[..length]);
                }
            }
            Err(e) => {
                tracing::error!(?e, "decoding error");
            }
        }
    }
    Ok(buffer)
}
