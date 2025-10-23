use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub enum AudioMessage {
    SetPlaybackSpeed(f32),
    SetReverse(bool),
    SetDuration(i32),
    Play {
        samples: Vec<f32>,
    },
    Samples {
        samples: Vec<f32>,
        sender: std::sync::mpsc::SyncSender<()>,
    },
    EndOfTrack,
    Pause,
    SubscribeOnPlayEvents(tokio::sync::mpsc::UnboundedSender<anyhow::Result<usize>>),
}

pub struct AudioBackend {
    buffer: Vec<f32>,
    device: cpal::Device,
    config: cpal::StreamConfig,
    playing: Arc<AtomicBool>,
    speed: f32,
    reverse: bool,
    duration_ms: i32,
    receiver: std::sync::mpsc::Receiver<AudioMessage>,
    subscribers: Vec<tokio::sync::mpsc::UnboundedSender<anyhow::Result<usize>>>,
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
        // info!(?message, "processing");
        match message {
            AudioMessage::SetPlaybackSpeed(speed) => self.speed = speed,
            AudioMessage::SetReverse(reverse) => self.reverse = reverse,
            AudioMessage::SetDuration(duration) => self.duration_ms = duration,
            AudioMessage::Pause => {}
            AudioMessage::SubscribeOnPlayEvents(sender) => self.subscribers.push(sender),
            AudioMessage::Samples {
                mut samples,
                sender,
            } => {
                // info!("received {} samples", samples.len());
                self.buffer.append(&mut samples);
                // info!("total size is {}", self.buffer.len());
                if self.buffer.len() >= self.expected_buffer_size() {
                    self.play_buffer()?;
                }
                let _ = sender.send(());
            }
            AudioMessage::EndOfTrack => {
                tracing::warn!(
                    "Expected {} samples, but the player stopped after {}. Playing what we have.",
                    self.expected_buffer_size(),
                    self.buffer.len()
                );
                self.play_buffer()?;
            }
            AudioMessage::Play { samples } => {
                self.buffer = samples;
                self.play_buffer()?;
            }
        }
        Ok(())
    }

    fn wait_on_pause(&mut self) {
        loop {
            if let Ok(message) = self.receiver.recv_timeout(Duration::from_millis(100)) {
                if let AudioMessage::Pause = message {
                    break;
                }
                self.process_command(message).unwrap();
            } else if !self.playing.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
        }
    }

    fn expected_buffer_size(&self) -> usize {
        (librespot::playback::SAMPLES_PER_SECOND as f32 * self.duration_ms as f32 / 1000.0
            * self.speed) as usize
            & !1
    }

    fn play_buffer(&mut self) -> anyhow::Result<()> {
        tracing::info!("Playing {} samples", self.buffer.len());

        let mut buffer = std::mem::take(&mut self.buffer);

        buffer.truncate(self.expected_buffer_size());

        let samples_per_second = self.config.sample_rate.0 * self.config.channels as u32;

        // let duration_ms = (buffer.len() as f32 * 1000.0
        //     / librespot::playback::SAMPLES_PER_SECOND as f32
        //     / self.speed as f32) as usize;

        if self.reverse {
            buffer.reverse();
            for pair in buffer.chunks_exact_mut(2) {
                pair.swap(0, 1);
            }
        }
        if self.config.sample_rate.0 != librespot::playback::SAMPLE_RATE || self.speed != 1.0 {
            buffer = resample(
                &buffer,
                (self.config.sample_rate.0 as f32 / self.speed) as usize,
            );
        }

        let duration_ms = (buffer.len() * 1000) / samples_per_second as usize;

        match self.start_playback(buffer) {
            Ok(_stream) => {
                self.subscribers
                    .retain(|sender| sender.send(Ok(duration_ms)).is_ok());
                self.wait_on_pause();
                self.playing
                    .store(false, std::sync::atomic::Ordering::Release);
            }
            Err(e) => {
                self.subscribers.retain(|sender| {
                    sender
                        .send(Err(anyhow::anyhow!("Failed to start playback: {e}")))
                        .is_ok()
                });
            }
        }
        Ok(())
    }

    fn start_playback(&mut self, buffer: Vec<f32>) -> anyhow::Result<cpal::Stream> {
        tracing::warn!(self.speed, self.reverse, len = buffer.len(), "Playing");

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
                        playing.store(false, std::sync::atomic::Ordering::Relaxed);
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
                    buffer: Vec::new(),
                    device,
                    config,
                    receiver,
                    speed: 1.0,
                    reverse: false,
                    duration_ms: 10000,
                    subscribers: Vec::new(),
                    playing: Arc::new(AtomicBool::new(false)),
                };

                backend.process_commands().unwrap();
                tracing::info!("Audio thread is closed");
            })?;

        Ok(AudioThread { sender })
    }

    pub fn sub_on_play_events(
        &self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<anyhow::Result<usize>> {
        let (event_sender, event_receiver) = tokio::sync::mpsc::unbounded_channel();
        self.sender
            .send(AudioMessage::SubscribeOnPlayEvents(event_sender))
            .ok();
        event_receiver
    }

    // pub fn commands_sender(&self) -> std::sync::mpsc::SyncSender<AudioMessage> {
    //     self.sender.clone()
    // }

    pub fn set_duration(&self, duration: i32) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::SetDuration(duration))?;
        Ok(())
    }

    pub fn pause(&self) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::Pause)?;
        Ok(())
    }

    pub fn set_playback_speed(&self, speed: f32) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::SetPlaybackSpeed(speed))?;
        Ok(())
    }

    pub fn set_reverse(&self, reversed: bool) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::SetReverse(reversed))?;
        Ok(())
    }

    pub fn play(&self, samples: Vec<f32>) -> anyhow::Result<()> {
        self.sender.send(AudioMessage::Play { samples })?;
        Ok(())
    }

    /// Push samples from librespot backend to the audio thread.
    /// The audio thread will start playback automatically when the required
    /// number of samples is received. This function blocks librespot
    /// backend thread until playback is finished.
    pub fn spotify_push_samples(&self, samples: Vec<f32>) -> anyhow::Result<()> {
        // Rendezvous channel is used to block librespot thread while audio
        // is playing. This is done to avoid buffering more samples than
        // needed. Note that librespot is running this code on a dedicated
        // thread with separate tokio runtime but not in an async function
        // so we cannot await here.
        let (sender, recevier) = std::sync::mpsc::sync_channel(0);
        self.sender
            .send(AudioMessage::Samples { samples, sender })?;
        recevier.recv()?;
        Ok(())
    }

    pub fn spotify_flush_samples(&self) -> anyhow::Result<()> {
        // The audio thread will not start playback until it receives
        // required number of samples. This means that when player reaches
        // the end of the song, the game will block since the audio thread
        // is expecting more samples to start new round.
        // Ideally this sould never happend if the duration is set right.
        // But just to be safe we can send EndOfTrack message to audio
        // thread to play what we have
        self.sender.send(AudioMessage::EndOfTrack)?;
        Ok(())
    }
}

fn cpal_device() -> anyhow::Result<(cpal::Device, cpal::StreamConfig)> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .context("No output device is available")?;

    let config = device
        .supported_output_configs()?
        .filter(|c| c.channels() == 2)
        .filter_map(|c| c.try_with_sample_rate(cpal::SampleRate(librespot::playback::SAMPLE_RATE)))
        .next()
        .or_else(|| device.default_output_config().ok())
        .expect("The output device should support default config");

    let config = config.config();
    Ok((device, config))
}

pub fn decode_sound(path: impl AsRef<Path>) -> anyhow::Result<Vec<f32>> {
    let file = Box::new(std::fs::File::open(path).context("while opening buzz file")?);
    let mut probed = symphonia::default::get_probe()
        .format(
            &Default::default(),
            symphonia::core::io::MediaSourceStream::new(file, Default::default()),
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
