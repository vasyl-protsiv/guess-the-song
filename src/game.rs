use std::collections::{HashMap, HashSet, VecDeque};

use spotify::SpotifyProvider;

use crate::protocol;

#[derive(Default)]
pub struct Player {
    scores: Vec<f32>,
    username: String,
    sender: Option<tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>>,
    confirmed: bool,
}

#[derive(Debug, Clone)]
pub enum GameState {
    WaitingOnRoundStart {
        round: usize,
    },
    Listening {
        started: tokio::time::Instant,
        deadline: tokio::time::Instant,
    },
    Guessing {
        player: String,
        started: tokio::time::Instant,
        deadline: tokio::time::Instant,
    },
    WaitingOnCorrectAnswer,
}

#[derive(Debug)]
enum GameEvent {
    StartRound,
    Buzz,
    Replay,
    EndGuess,
    ShowAnswer,
    PlayerJoined {
        sender: tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>,
    },
    SubmitScore {
        score: f32,
    },
    PlayerDisconnected,
    UpdateSettings {
        settings: protocol::GameSettings,
    },
}

struct Game {
    receiver: tokio::sync::mpsc::Receiver<(GameEvent, String)>,
    state: GameState,
    players: Vec<Player>,
    rounds: Vec<spotify::Round>,
    buzz_queue: VecDeque<String>,
    buzzed_players: HashSet<String>,
    provider: SpotifyProvider,
    settings: protocol::GameSettings,
}

#[derive(Clone)]
pub struct GameHandle {
    sender: tokio::sync::mpsc::Sender<(GameEvent, String)>,
}

impl GameHandle {
    pub fn new(provider: SpotifyProvider) -> Self {
        let (sender, receiver) = tokio::sync::mpsc::channel(8);
        let game = Game {
            state: GameState::WaitingOnRoundStart { round: 0 },
            receiver,
            players: Vec::new(),
            rounds: Vec::new(),
            buzz_queue: VecDeque::new(),
            provider,
            buzzed_players: HashSet::new(),
            settings: protocol::GameSettings {
                playlist_url: "spotify:playlist:37i9dQZF1DX1rVvRgjX59F".into(),
                listening_duration_ms: 10000,
                guessing_duration_ms: 10000,
                reverse: false,
                speed: 1.0,
            },
        };
        tokio::spawn(run_game_loop(game));

        Self { sender }
    }

    pub async fn join(
        &self,
        player: String,
        sender: tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>,
    ) -> anyhow::Result<()> {
        self.sender
            .send((GameEvent::PlayerJoined { sender }, player))
            .await?;
        Ok(())
    }

    pub async fn buzz(&self, player: String) -> anyhow::Result<()> {
        self.sender.send((GameEvent::Buzz, player)).await?;
        Ok(())
    }

    pub async fn end_guess(&self, player: String) -> anyhow::Result<()> {
        self.sender.send((GameEvent::EndGuess, player)).await?;
        Ok(())
    }

    pub async fn start_round(&self, player: String) -> anyhow::Result<()> {
        self.sender.send((GameEvent::StartRound, player)).await?;
        Ok(())
    }

    pub async fn replay(&self, player: String) -> anyhow::Result<()> {
        self.sender.send((GameEvent::Replay, player)).await?;
        Ok(())
    }

    pub async fn show_answer(&self, player: String) -> anyhow::Result<()> {
        self.sender.send((GameEvent::ShowAnswer, player)).await?;
        Ok(())
    }

    pub async fn submit_score(&self, player: String, score: f32) -> anyhow::Result<()> {
        self.sender
            .send((GameEvent::SubmitScore { score }, player))
            .await?;
        Ok(())
    }

    pub async fn disconnect(&self, player: String) -> anyhow::Result<()> {
        self.sender
            .send((GameEvent::PlayerDisconnected, player))
            .await?;
        Ok(())
    }

    pub async fn update_settings(
        &self,
        player: String,
        settings: protocol::GameSettings,
    ) -> anyhow::Result<()> {
        self.sender
            .send((GameEvent::UpdateSettings { settings }, player))
            .await?;
        Ok(())
    }
}

async fn run_game_loop(mut game: Game) {
    loop {
        match game.state {
            GameState::Listening { deadline, .. } | GameState::Guessing { deadline, .. } => {
                match tokio::time::timeout_at(deadline, game.receiver.recv()).await {
                    Ok(Some((event, player))) => {
                        game.handle_event(event, player).await.unwrap();
                    }
                    Ok(None) => break,
                    Err(_) => match game.state {
                        GameState::Listening { .. } => game.on_listening_finished().await,
                        GameState::Guessing { .. } => game.on_guessing_finished().await,
                        _ => unreachable!(),
                    },
                };
            }
            _ => {
                if let Some((event, player)) = game.receiver.recv().await {
                    game.handle_event(event, player).await.unwrap();
                }
            }
        };
    }
}

impl Game {
    async fn on_listening_finished(&mut self) {
        self.provider.pause().await.unwrap();
        self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
            protocol::GameStateUpdate::WaitingOnCorrectAnswer,
        ))
        .await;
        self.state = GameState::WaitingOnCorrectAnswer;
    }

    async fn on_guessing_finished(&mut self) {
        if let Some(player) = self.buzz_queue.pop_front() {
            let duration =
                tokio::time::Duration::from_millis(self.settings.guessing_duration_ms as u64);
            let started = tokio::time::Instant::now();
            let deadline = started + duration;
            self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                protocol::GameStateUpdate::Guessing {
                    player: player.clone(),
                    time_remaining_ms: duration.as_millis() as i64,
                    total_duration_ms: duration.as_millis() as i64,
                },
            ))
            .await;
            self.state = GameState::Guessing {
                player,
                started,
                deadline,
            };
        } else {
            self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                protocol::GameStateUpdate::WaitingOnCorrectAnswer,
            ))
            .await;
            self.state = GameState::WaitingOnCorrectAnswer;
        }
    }

    fn client_game_state(&self) -> protocol::GameStateUpdate {
        match &self.state {
            GameState::WaitingOnRoundStart { round } => {
                protocol::GameStateUpdate::WaitingOnRoundStart {
                    last_round_answer: self.rounds.iter().last().map(|round| {
                        protocol::CorrectAnswer {
                            name: round.name(),
                            artist: round.artist(),
                            album_cover_url: round.album_cover_url(),
                        }
                    }),
                    round: *round,
                }
            }
            GameState::Listening { deadline, started } => protocol::GameStateUpdate::Listening {
                time_remaining_ms: deadline
                    .duration_since(tokio::time::Instant::now())
                    .as_millis() as i64,
                total_duration_ms: deadline.duration_since(*started).as_millis() as i64,
            },
            GameState::Guessing {
                player,
                deadline,
                started,
            } => protocol::GameStateUpdate::Guessing {
                player: player.clone(),
                time_remaining_ms: deadline
                    .duration_since(tokio::time::Instant::now())
                    .as_millis() as i64,
                total_duration_ms: deadline.duration_since(*started).as_millis() as i64,
            },
            GameState::WaitingOnCorrectAnswer => protocol::GameStateUpdate::WaitingOnCorrectAnswer,
        }
    }

    async fn handle_event(&mut self, event: GameEvent, username: String) -> anyhow::Result<()> {
        tracing::info!(?event, ?username, "Precessing game event");
        match (&self.state, event) {
            (_, GameEvent::PlayerJoined { sender }) => {
                if let Some(idx) = self.players.iter().position(|p| p.username == username) {
                    let update = protocol::PlayerUpdate {
                        scores: None,
                        online: Some(true),
                        confirmed: None,
                    };
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                        protocol::UpdatePlayers([(username.clone(), update)].into()),
                    ))
                    .await;
                    self.players[idx].sender = Some(sender.clone());
                } else {
                    let update = protocol::PlayerUpdate {
                        scores: Some(Vec::new()),
                        online: Some(true),
                        confirmed: Some(false),
                    };
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                        protocol::UpdatePlayers([(username.clone(), update)].into()),
                    ))
                    .await;

                    let scores = vec![0.0; self.rounds.len()];
                    self.players.push(Player {
                        scores,
                        username: username.clone(),
                        sender: Some(sender.clone()),
                        confirmed: false,
                    });
                }

                let client_players_state = self.client_players_state();
                sender
                    .send(protocol::ClientBoundPacket::UpdatePlayers(
                        client_players_state,
                    ))
                    .await
                    .inspect_err(|e| {
                        tracing::warn!(?e, "Failed to send packet to player {}", username)
                    })
                    .ok();

                let client_game_state = self.client_game_state();
                sender
                    .send(protocol::ClientBoundPacket::UpdateGameState(
                        client_game_state,
                    ))
                    .await
                    .inspect_err(|e| {
                        tracing::warn!(?e, "Failed to send packet to player {}", username)
                    })
                    .ok();

                sender
                    .send(protocol::ClientBoundPacket::UpdateSettings(
                        self.settings.clone(),
                    ))
                    .await
                    .inspect_err(|e| {
                        tracing::warn!(?e, "Failed to send packet to player {}", username)
                    })
                    .ok();
            }
            (_, GameEvent::PlayerDisconnected) => {
                let player = self
                    .players
                    .iter_mut()
                    .find(|p| p.username == username)
                    .unwrap();
                player.sender = None;

                tracing::warn!(%username, "Player has disconnected");

                let update = protocol::PlayerUpdate {
                    scores: None,
                    online: Some(false),
                    confirmed: None,
                };
                self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                    protocol::UpdatePlayers([(username.clone(), update)].into()),
                ))
                .await;
            }
            (GameState::WaitingOnRoundStart { round }, GameEvent::SubmitScore { score }) => {
                let player = self
                    .players
                    .iter_mut()
                    .find(|p| p.username == username)
                    .unwrap();
                if let Some(current_score) = player.scores.last_mut()
                    && *current_score != score
                {
                    *current_score = score;
                    let update = protocol::PlayerUpdate {
                        scores: Some([(round - 1, score)].into()),
                        online: None,
                        confirmed: Some(false),
                    };

                    self.reset_confirmations().await;
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                        protocol::UpdatePlayers([(username, update)].into()),
                    ))
                    .await;
                }
            }
            (GameState::WaitingOnRoundStart { .. }, GameEvent::StartRound) => {
                let player = self
                    .players
                    .iter_mut()
                    .find(|p| p.username == username)
                    .unwrap();
                if !player.confirmed {
                    player.confirmed = true;

                    let update = protocol::PlayerUpdate {
                        scores: None,
                        online: None,
                        confirmed: Some(true),
                    };
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                        protocol::UpdatePlayers([(username.clone(), update)].into()),
                    ))
                    .await;
                }

                let confirmed = self
                    .players
                    .iter()
                    .all(|p| p.confirmed || p.sender.is_none());

                if confirmed {
                    let round = self.provider.new_round(&self.settings).await?;
                    let duration = tokio::time::Duration::from_millis(round.duration() as u64);
                    self.rounds.push(round);
                    for player in &mut self.players {
                        player.scores.push(0.0);
                        assert_eq!(player.scores.len(), self.rounds.len());
                    }
                    self.buzzed_players.clear();

                    let started = tokio::time::Instant::now();
                    let deadline = started + duration;

                    self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                        protocol::GameStateUpdate::Listening {
                            time_remaining_ms: duration.as_millis() as i64,
                            total_duration_ms: duration.as_millis() as i64,
                        },
                    ))
                    .await;
                    self.reset_confirmations().await;

                    self.state = GameState::Listening { deadline, started };
                }
            }
            (GameState::WaitingOnRoundStart { .. }, GameEvent::UpdateSettings { settings }) => {
                let mut updated = false;
                if self.settings.playlist_url != settings.playlist_url {
                    if let Ok(uri) = self.provider.set_playlist(&settings.playlist_url).await {
                        tracing::info!(playlist = uri, "Playlist changed succesfully");
                        self.settings.playlist_url = uri;
                        updated = true;
                    } else if let Ok(uri) = self.provider.set_artist(&settings.playlist_url).await {
                        tracing::info!(playlist = uri, "Playlist changed succesfully");
                        self.settings.playlist_url = uri;
                        updated = true;
                    } else {
                        tracing::warn!(
                            playlist = settings.playlist_url,
                            "Failed to change playlist"
                        );
                    }
                }
                if self.settings.guessing_duration_ms != settings.guessing_duration_ms {
                    self.settings.guessing_duration_ms = settings.guessing_duration_ms;
                    tracing::info!(
                        guessing_duration = settings.guessing_duration_ms,
                        "Guessing duration changed"
                    );
                    updated = true;
                }
                if self.settings.listening_duration_ms != settings.listening_duration_ms {
                    self.settings.listening_duration_ms = settings.listening_duration_ms;
                    tracing::info!(
                        listening_duration = settings.listening_duration_ms,
                        "Listening duration changed"
                    );
                    updated = true;
                }
                if self.settings.speed != settings.speed {
                    self.settings.speed = settings.speed;
                    self.provider.set_playback_speed(self.settings.speed)?;
                    tracing::info!(playback_speed = settings.speed, "Playback speed changed");
                    updated = true;
                }
                if self.settings.reverse != settings.reverse {
                    self.settings.reverse = settings.reverse;
                    self.provider.set_reverse(self.settings.reverse)?;
                    tracing::info!(
                        playback_reverse = settings.reverse,
                        "Playback reverse changed"
                    );
                    updated = true;
                }
                if updated {
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdateSettings(
                        self.settings.clone(),
                    ))
                    .await;
                }
            }
            (GameState::Listening { .. }, GameEvent::Buzz) => {
                if self.buzzed_players.insert(username.clone()) {
                    self.buzz_queue.push_back(username);
                }
                self.provider.pause().await?;
                self.on_guessing_finished().await;
            }
            (
                GameState::Guessing {
                    player: guessing_player,
                    ..
                },
                GameEvent::EndGuess,
            ) => {
                if guessing_player == &username {
                    self.on_guessing_finished().await;
                }
            }
            (GameState::Guessing { .. }, GameEvent::Buzz) => {
                if self.buzzed_players.insert(username.clone()) {
                    self.buzz_queue.push_back(username);
                }
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::Buzz) => {
                if self.buzzed_players.insert(username.clone()) {
                    self.buzz_queue.push_back(username);
                }
                self.on_guessing_finished().await;
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::Replay) => {
                let round = self.rounds.last().unwrap();
                self.provider.replay(round).await?;

                let duration = tokio::time::Duration::from_millis(round.duration() as u64);
                let started = tokio::time::Instant::now();
                let deadline = started + duration;

                self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                    protocol::GameStateUpdate::Listening {
                        time_remaining_ms: duration.as_millis() as i64,
                        total_duration_ms: duration.as_millis() as i64,
                    },
                ))
                .await;

                self.state = GameState::Listening { deadline, started };
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::ShowAnswer) => {
                let player = self
                    .players
                    .iter_mut()
                    .find(|p| p.username == username)
                    .unwrap();
                if !player.confirmed {
                    player.confirmed = true;

                    let update = protocol::PlayerUpdate {
                        scores: None,
                        online: None,
                        confirmed: Some(true),
                    };
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
                        protocol::UpdatePlayers([(username.clone(), update)].into()),
                    ))
                    .await;
                }

                let confirmed = self
                    .players
                    .iter()
                    .all(|p| p.confirmed || p.sender.is_none());

                if confirmed {
                    self.reset_confirmations().await;
                    let round = self.rounds.last().unwrap();
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                        protocol::GameStateUpdate::WaitingOnRoundStart {
                            last_round_answer: Some(protocol::CorrectAnswer {
                                name: round.name(),
                                artist: round.artist(),
                                album_cover_url: round.album_cover_url(),
                            }),
                            round: self.rounds.len(),
                        },
                    ))
                    .await;
                    self.state = GameState::WaitingOnRoundStart {
                        round: self.rounds.len(),
                    };
                }
            }
            (state, event) => tracing::warn!(?state, ?event, "Unexpected event for this state"),
        }
        Ok(())
    }

    async fn reset_confirmations(&mut self) {
        let mut updates = HashMap::new();
        for player in &mut self.players {
            if player.confirmed {
                player.confirmed = false;
                let update = protocol::PlayerUpdate {
                    scores: None,
                    online: None,
                    confirmed: Some(false),
                };
                updates.insert(player.username.clone(), update);
            }
        }
        self.broadcast_packet(protocol::ClientBoundPacket::UpdatePlayers(
            protocol::UpdatePlayers(updates),
        ))
        .await;
    }

    fn client_players_state(&self) -> protocol::UpdatePlayers {
        protocol::UpdatePlayers(
            self.players
                .iter()
                .map(|p| {
                    let scores = p
                        .scores
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, s)| *s != 0.0)
                        .collect::<Vec<_>>();
                    let update = protocol::PlayerUpdate {
                        scores: Some(scores),
                        online: Some(p.sender.is_some()),
                        confirmed: Some(p.confirmed),
                    };
                    (p.username.clone(), update)
                })
                .collect::<HashMap<_, _>>(),
        )
    }

    async fn broadcast_packet(&self, packet: protocol::ClientBoundPacket) {
        let futures = self.players.iter().map(|player| async {
            if let Some(sender) = player.sender.as_ref() {
                if let Err(e) = sender.send(packet.clone()).await {
                    tracing::warn!(?e, "Failed to send packet to player {}", player.username);
                }
            }
        });
        futures::future::join_all(futures).await;
    }
}

pub mod spotify {
    use std::sync::Arc;

    use anyhow::Context;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use librespot::{
        core::{Session, SessionConfig, SpotifyId, cache::Cache},
        discovery::Credentials,
        metadata::{Album, Artist, Metadata, Playlist, Track},
        oauth::OAuthToken,
        playback::{
            SAMPLE_RATE, audio_backend,
            config::PlayerConfig,
            mixer::NoOpVolume,
            player::{Player, PlayerEvent},
        },
    };
    use rand::{Rng, rng, seq::SliceRandom};
    use serde::{Deserialize, Serialize};
    use tracing::info;

    use crate::cover_cache;

    #[derive(Debug, Deserialize, Serialize)]
    pub struct SpotifySecrets {
        client_id: String,
        client_secret: String,
        token: Option<String>,
    }

    pub struct SpotifyProvider {
        player: Arc<Player>,
        playlist: Playlist,
        shuffle_order: Vec<SpotifyId>,
        session: Session,
        cover_cache: cover_cache::CoverCacheHandle,
        playback_start: tokio::sync::mpsc::UnboundedReceiver<()>,
        sender: std::sync::mpsc::Sender<PlaybackMessage>,
    }

    pub struct Round {
        track: Track,
        /// Segment start timestamp in milliseconds
        start_ts: i64,
        /// Segment duration in milliseconds
        duration: i32,
        album_cover: String,
    }

    impl Round {
        pub fn name(&self) -> String {
            self.track.name.clone()
        }

        pub fn artist(&self) -> String {
            let artists = self
                .track
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>();

            artists.join(", ")
        }

        pub fn album_cover_url(&self) -> Option<String> {
            Some(self.album_cover.clone())
        }

        pub fn duration(&self) -> i32 {
            self.duration
        }
    }

    struct CpalBackend {
        buffer: Vec<f32>,
        // done: bool,
        device: cpal::Device,
        config: cpal::StreamConfig,
        // stream: Option<cpal::Stream>,
        speed: f32,
        reverse: bool,
        duration_ms: usize,
        playback_start: tokio::sync::mpsc::UnboundedSender<()>,
        receiver: std::sync::mpsc::Receiver<PlaybackMessage>,
    }

    enum PlaybackMessage {
        SetPlaybackSpeed(f32),
        SetReverse(bool),
        SetDuration(usize),
        Pause,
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
                .get(i as usize * 2 + channel)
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

    pub fn cpal_device() -> anyhow::Result<(cpal::Device, cpal::StreamConfig)> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .context("No output device is available")?;

        let config = device
            .supported_output_configs()?
            .filter(|c| c.channels() == 2)
            .filter_map(|c| {
                c.try_with_sample_rate(cpal::SampleRate(librespot::playback::SAMPLE_RATE))
            })
            .next()
            .or_else(|| device.default_output_config().ok())
            .expect("The output device should support default config");

        let config = config.config();
        Ok((device, config))
    }

    impl CpalBackend {
        fn process_updates(&mut self) {
            while let Ok(message) = self.receiver.try_recv() {
                match message {
                    PlaybackMessage::SetPlaybackSpeed(speed) => self.speed = speed,
                    PlaybackMessage::SetReverse(reverse) => self.reverse = reverse,
                    PlaybackMessage::SetDuration(duration) => self.duration_ms = duration,
                    PlaybackMessage::Pause => {}
                }
            }
        }

        fn wait_on_pause(&mut self) {
            while let Ok(message) = self.receiver.recv() {
                match message {
                    PlaybackMessage::SetPlaybackSpeed(speed) => self.speed = speed,
                    PlaybackMessage::SetReverse(reverse) => self.reverse = reverse,
                    PlaybackMessage::Pause => return,
                    PlaybackMessage::SetDuration(duration) => self.duration_ms = duration,
                }
            }
        }

        fn expected_buffer_size(&self) -> usize {
            (librespot::playback::SAMPLES_PER_SECOND as f32 * self.duration_ms as f32 / 1000.0
                * self.speed) as usize
                & !1
        }

        fn play_buffer(&mut self) {
            tracing::info!("Playing {} samples", self.buffer.len());
            let mut buffer = std::mem::take(&mut self.buffer);
            tracing::warn!(self.speed, self.reverse, len = buffer.len(), "Playing");
            buffer.truncate(self.expected_buffer_size());

            if self.reverse {
                buffer.reverse();
                for pair in buffer.chunks_exact_mut(2) {
                    pair.swap(0, 1);
                }
            }
            if self.config.sample_rate.0 != SAMPLE_RATE || self.speed != 1.0 {
                buffer = resample(
                    &buffer,
                    (self.config.sample_rate.0 as f32 / self.speed) as usize,
                );
            }

            let mut pos = 0;

            let stream = self
                .device
                .build_output_stream(
                    &self.config,
                    move |output: &mut [f32], _info| {
                        for sample_out in output.iter_mut() {
                            *sample_out = *buffer.get(pos as usize).unwrap_or(&0.0) as f32;
                            pos += 1;
                        }
                    },
                    |err| tracing::error!("Stream error: {}", err),
                    None,
                )
                .inspect_err(|e| tracing::error!("CPAL error: {}", e))
                .ok()
                .unwrap();

            stream.play().unwrap();
            self.playback_start.send(()).unwrap();
            self.wait_on_pause();
        }
    }

    impl audio_backend::Sink for CpalBackend {
        fn write(
            &mut self,
            packet: librespot::playback::decoder::AudioPacket,
            _converter: &mut librespot::playback::convert::Converter,
        ) -> audio_backend::SinkResult<()> {
            let mut samples = packet
                .samples()
                .unwrap()
                .iter()
                .map(|v| *v as f32)
                .collect::<Vec<_>>();
            self.buffer.append(&mut samples);

            // tracing::warn!("buffer size {}", self.buffer.len());
            if self.buffer.len() >= self.expected_buffer_size() {
                self.play_buffer();
            }
            Ok(())
        }

        fn start(&mut self) -> audio_backend::SinkResult<()> {
            self.process_updates();
            // tracing::warn!("start");
            Ok(())
        }

        // fn stop(&mut self) -> audio_backend::SinkResult<()> {
        //     tracing::warn!("backend stop");
        //     if !self.buffer.is_empty() {
        //         // Assuming that stop is called because the end of the track is reached
        //         tracing::warn!(
        //             "Expected {} samples, but the player stopped after {}. Playing what we have.",
        //             self.expected_buffer_size(),
        //             self.buffer.len()
        //         );
        //         self.play_buffer();
        //     }
        //     Ok(())
        // }
    }

    const CACHE: &str = ".cache";
    const CACHE_FILES: &str = ".cache/files";

    impl SpotifyProvider {
        pub async fn new(
            oauth_token: OAuthToken,
            cover_cache: cover_cache::CoverCacheHandle,
        ) -> anyhow::Result<Self> {
            let cache = Cache::new(Some(CACHE), None, Some(CACHE_FILES), None)?;

            let credentials = cache
                .credentials()
                .unwrap_or_else(|| Credentials::with_access_token(&oauth_token.access_token));

            let session = Session::new(SessionConfig::default(), Some(cache));
            session.connect(credentials, true).await?;

            let (device, config) = cpal_device()?;

            let (playback_start_tx, playback_start_rx) = tokio::sync::mpsc::unbounded_channel();
            let (playback_messages_tx, playback_messages_rx) = std::sync::mpsc::channel();

            let player = Player::new(
                PlayerConfig::default(),
                session.clone(),
                Box::new(NoOpVolume),
                move || {
                    Box::new(CpalBackend {
                        buffer: Vec::new(),
                        device,
                        config,
                        playback_start: playback_start_tx,
                        receiver: playback_messages_rx,
                        speed: 1.0,
                        reverse: false,
                        duration_ms: 10000,
                    })
                },
            );

            let sender = playback_messages_tx.clone();
            let mut player_events = player.get_player_event_channel();
            let player_clone = player.clone();
            tokio::spawn(async move {
                while let Some(event) = player_events.recv().await {
                    if let PlayerEvent::EndOfTrack { .. } = event {
                        tracing::warn!("End of track. Pausing the player");
                        playback_messages_tx.send(PlaybackMessage::Pause).unwrap();
                        player_clone.pause();
                    }
                    info!(?event, "player event");
                }
            });

            let playlist_uri = "spotify:playlist:37i9dQZF1DX1rVvRgjX59F";
            let id = SpotifyId::from_uri(playlist_uri)?;
            let playlist = Playlist::get(&session, &id).await?;

            Ok(Self {
                playlist,
                session,
                cover_cache,
                player,
                shuffle_order: Vec::new(),
                playback_start: playback_start_rx,
                sender,
            })
        }

        async fn update_session(&mut self) -> anyhow::Result<()> {
            if self.session.is_invalid() {
                tracing::warn!(
                    "Session {} is invalid. Trying to reconnect",
                    self.session.session_id()
                );
                let cache = Cache::new(Some(CACHE), None, Some(CACHE_FILES), None)?;
                let credentials = cache
                    .credentials()
                    .context("Saved credentials are missing in cache")?;
                self.session = Session::new(SessionConfig::default(), Some(cache));
                self.session
                    .connect(credentials, true)
                    .await
                    .context("While updating session")?;
                self.player.set_session(self.session.clone());
                tracing::info!("New sesssion id: {}", self.session.session_id());
            }
            if self.player.is_invalid() {
                panic!("player is invalid");
                // tracing::warn!("Player is invalid. Trying to restart",);
                // let backend = audio_backend::find(None).unwrap();
                // self.player = Player::new(
                //     PlayerConfig::default(),
                //     self.session.clone(),
                //     Box::new(NoOpVolume),
                //     move || backend(None, AudioFormat::default()),
                // );
            }
            Ok(())
        }

        pub async fn set_playlist(&mut self, playlist: &str) -> anyhow::Result<String> {
            self.update_session().await?;
            let uri = if let Some(id) = playlist.strip_prefix("https://open.spotify.com/playlist/")
                && let Some(id) = id.get(..22)
            {
                &format!("spotify:playlist:{id}")
            } else {
                playlist
            };

            let id = SpotifyId::from_uri(uri)?;
            let playlist = Playlist::get(&self.session, &id).await?;
            self.playlist = playlist;
            self.shuffle_order = Vec::new();
            Ok(uri.into())
        }

        pub async fn set_artist(&mut self, artist: &str) -> anyhow::Result<String> {
            self.update_session().await?;
            let uri = if let Some(id) = artist.strip_prefix("https://open.spotify.com/artist/")
                && let Some(id) = id.get(..22)
            {
                &format!("spotify:artist:{id}")
            } else {
                artist
            };

            let id = SpotifyId::from_uri(uri)?;
            let artist = Artist::get(&self.session, &id).await?;

            let mut all_tracks = Vec::new();

            for album_id in artist.albums_current().chain(artist.singles_current()) {
                let album = Album::get(&self.session, album_id).await?;
                let mut tracks = album.tracks().copied().collect();
                all_tracks.append(&mut tracks);
            }
            all_tracks.shuffle(&mut rng());

            self.shuffle_order = all_tracks;
            Ok(uri.into())
        }

        pub async fn new_round(
            &mut self,
            settings: &crate::protocol::GameSettings,
        ) -> anyhow::Result<Round> {
            self.update_session().await?;

            if self.shuffle_order.is_empty() {
                self.shuffle_order = self.playlist.tracks().copied().collect();
                self.shuffle_order.shuffle(&mut rng());
            }

            let mut track = None;
            while let Some(track_id) = self.shuffle_order.pop() {
                track = Track::get(&self.session, &track_id).await.ok();
                let Some(t) = &track else {
                    continue;
                };

                if t.files.is_empty() && t.alternatives.is_empty() {
                    tracing::warn!(
                        "Skipping track {} ({}) because of missing files",
                        t.name,
                        track_id
                    );
                    track = None;
                } else {
                    break;
                }
            }

            let Some(track) = track else {
                anyhow::bail!("No more songs to play")
            };

            let album_cover_id = track.album.covers.0[0].id;
            let key = format!("{album_cover_id}.png");
            self.cover_cache
                .store_spotify(key.clone(), album_cover_id, self.session.clone())
                .await?;

            let real_segment_duration =
                (settings.listening_duration_ms as f32 * settings.speed).ceil() as i32;
            let real_segment_duration = real_segment_duration.min(track.duration);
            let start_ts = rng().random_range(0..=track.duration - real_segment_duration) as i64;
            let duration = (real_segment_duration as f32 / settings.speed).floor() as i32;

            self.sender
                .send(PlaybackMessage::SetDuration(duration as usize))?;
            self.player.load(track.id, true, start_ts as u32);

            self.playback_start.recv().await;

            Ok(Round {
                track,
                start_ts,
                duration,
                album_cover: format!("/album_cover/{key}"),
            })
        }

        pub async fn replay(&mut self, round: &Round) -> anyhow::Result<()> {
            self.update_session().await?;
            self.player
                .load(round.track.id, true, round.start_ts as u32);
            self.playback_start.recv().await;
            Ok(())
        }

        pub async fn pause(&mut self) -> anyhow::Result<()> {
            self.update_session().await?;
            self.player.pause();
            self.sender.send(PlaybackMessage::Pause)?;
            Ok(())
        }

        pub fn set_playback_speed(&mut self, speed: f32) -> anyhow::Result<()> {
            self.sender.send(PlaybackMessage::SetPlaybackSpeed(speed))?;
            Ok(())
        }

        pub fn set_reverse(&mut self, reversed: bool) -> anyhow::Result<()> {
            self.sender.send(PlaybackMessage::SetReverse(reversed))?;
            Ok(())
        }
    }
}
