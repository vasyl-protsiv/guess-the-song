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

#[derive(Debug)]
pub enum GameState {
    WaitingOnRoundStart,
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
            state: GameState::WaitingOnRoundStart,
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
            protocol::GameStateUpdate {
                params: protocol::GameStateParams::WaitingOnCorrectAnswer,
                round: self.rounds.len(),
            },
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
                protocol::GameStateUpdate {
                    params: protocol::GameStateParams::Guessing {
                        player: player.clone(),
                        time_remaining_ms: duration.as_millis() as i64,
                        total_duration_ms: duration.as_millis() as i64,
                    },
                    round: self.rounds.len(),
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
                protocol::GameStateUpdate {
                    params: protocol::GameStateParams::WaitingOnCorrectAnswer,
                    round: self.rounds.len(),
                },
            ))
            .await;
            self.state = GameState::WaitingOnCorrectAnswer;
        }
    }

    fn client_game_state(&self) -> protocol::GameStateUpdate {
        let params = match &self.state {
            GameState::WaitingOnRoundStart => {
                protocol::GameStateParams::WaitingOnRoundStart {
                    last_round_answer: self.rounds.iter().last().map(|round| {
                        protocol::CorrectAnswer {
                            name: round.name(),
                            artist: round.artist(),
                            album_cover_url: round.album_cover_url(),
                        }
                    }),
                }
            }
            GameState::Listening { deadline, started } => protocol::GameStateParams::Listening {
                time_remaining_ms: deadline
                    .duration_since(tokio::time::Instant::now())
                    .as_millis() as i64,
                total_duration_ms: deadline.duration_since(*started).as_millis() as i64,
            },
            GameState::Guessing {
                player,
                deadline,
                started,
            } => protocol::GameStateParams::Guessing {
                player: player.clone(),
                time_remaining_ms: deadline
                    .duration_since(tokio::time::Instant::now())
                    .as_millis() as i64,
                total_duration_ms: deadline.duration_since(*started).as_millis() as i64,
            },
            GameState::WaitingOnCorrectAnswer => protocol::GameStateParams::WaitingOnCorrectAnswer,
        };

        protocol::GameStateUpdate {
            params,
            round: self.rounds.len(),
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
            (GameState::WaitingOnRoundStart, GameEvent::SubmitScore { score }) => {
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
                        scores: Some([(self.rounds.len() - 1, score)].into()),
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
                        protocol::GameStateUpdate {
                            params: protocol::GameStateParams::Listening {
                                time_remaining_ms: duration.as_millis() as i64,
                                total_duration_ms: duration.as_millis() as i64,
                            },
                            round: self.rounds.len(),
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
                self.provider.play_buzz().await?;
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
                    protocol::GameStateUpdate {
                        params: protocol::GameStateParams::Listening {
                            time_remaining_ms: duration.as_millis() as i64,
                            total_duration_ms: duration.as_millis() as i64,
                        },
                        round: self.rounds.len(),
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
                        protocol::GameStateUpdate {
                            params: protocol::GameStateParams::WaitingOnRoundStart {
                                last_round_answer: Some(protocol::CorrectAnswer {
                                    name: round.name(),
                                    artist: round.artist(),
                                    album_cover_url: round.album_cover_url(),
                                }),
                            },
                            round: self.rounds.len(),
                        },
                    ))
                    .await;
                    self.state = GameState::WaitingOnRoundStart;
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
    use std::{
        path::Path,
        sync::{Arc, atomic::AtomicBool},
        time::Duration,
    };

    use anyhow::{Context, anyhow};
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
        audio_thread: AudioThread,
    }

    pub struct Round {
        track: Track,
        /// Segment start timestamp in milliseconds
        start_ts: i64,
        /// Segment duration in milliseconds
        duration: usize,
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

        pub fn duration(&self) -> usize {
            self.duration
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
                    info!("Audio thread is closed");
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
                    match message {
                        AudioMessage::Pause => break,
                        _ => {}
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
            if self.config.sample_rate.0 != SAMPLE_RATE || self.speed != 1.0 {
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
                            .send(Err(anyhow!("Failed to start playback: {}", e)))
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
                            *sample_out = *buffer.get(pos as usize).unwrap_or(&0.0);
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

    struct SenderBackend {
        handle: AudioThread,
    }

    impl audio_backend::Sink for SenderBackend {
        fn write(
            &mut self,
            packet: librespot::playback::decoder::AudioPacket,
            _converter: &mut librespot::playback::convert::Converter,
        ) -> audio_backend::SinkResult<()> {
            let samples = packet
                .samples()
                .unwrap()
                .iter()
                .map(|v| *v as f32)
                .collect::<Vec<_>>();
            tracing::debug!("Sink write {} samples", samples.len());

            self.handle.spotify_push_samples(samples).unwrap();
            Ok(())
        }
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

            let audio_thread = AudioThread::new()?;
            let audio_thread_clone = audio_thread.clone();
            let player = Player::new(
                PlayerConfig::default(),
                session.clone(),
                Box::new(NoOpVolume),
                move || {
                    Box::new(SenderBackend {
                        handle: audio_thread_clone,
                    })
                },
            );

            let mut player_events = player.get_player_event_channel();
            let audio_thread_clone = audio_thread.clone();
            tokio::spawn(async move {
                while let Some(event) = player_events.recv().await {
                    if let PlayerEvent::EndOfTrack { .. } = event {
                        audio_thread_clone.spotify_flush_samples().unwrap();
                    }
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
                audio_thread,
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

            self.audio_thread.set_duration(duration)?;
            let mut play_event = self.audio_thread.sub_on_play_events();
            self.player.load(track.id, true, start_ts as u32);
            let duration = play_event
                .recv()
                .await
                .context("while waiting on playback start")??;

            Ok(Round {
                track,
                start_ts,
                duration,
                album_cover: format!("/album_cover/{key}"),
            })
        }

        pub async fn replay(&mut self, round: &Round) -> anyhow::Result<()> {
            self.update_session().await?;

            let mut play_event = self.audio_thread.sub_on_play_events();
            self.player
                .load(round.track.id, true, round.start_ts as u32);
            play_event
                .recv()
                .await
                .context("while waiting on playback start")??;

            Ok(())
        }

        pub async fn play_buzz(&mut self) -> anyhow::Result<()> {
            let mut play_event = self.audio_thread.sub_on_play_events();
            let buffer = decode_sound("media/buzz.wav")?;

            // tracing::info!("buzz sound has {} samples", buffer.len());
            self.audio_thread.play(buffer)?;
            play_event
                .recv()
                .await
                .context("while waiting on playback start")??;
            Ok(())
        }

        pub async fn pause(&mut self) -> anyhow::Result<()> {
            self.update_session().await?;
            self.player.pause();
            self.audio_thread.pause()?;
            Ok(())
        }

        pub fn set_playback_speed(&mut self, speed: f32) -> anyhow::Result<()> {
            self.audio_thread.set_playback_speed(speed)?;
            Ok(())
        }

        pub fn set_reverse(&mut self, reversed: bool) -> anyhow::Result<()> {
            self.audio_thread.set_reverse(reversed)?;
            Ok(())
        }
    }
}
