use std::collections::{HashSet, VecDeque};

use spotify::SpotifyProvider;

use crate::protocol;

// #[derive(Default)]
// pub struct Round {
//     pub name: String,
//     pub artist: String,
// }

#[derive(Default)]
pub struct Player {
    pub scores: Vec<f32>,
    pub username: String,
    sender: Option<tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>>,
}

// #[derive(Default)]
// pub struct RoomState {
//     // pub rounds: Vec<Round>,
//     pub players: Vec<Player>,
//     buzz_queue: VecDeque<String>,
// }

// impl RoomState {
//     // pub fn new_round(&mut self) {
//     //     let round = Round {
//     //         name: "a".to_owned(),
//     //         artist: "b".to_owned(),
//     //     };
//     //     self.rounds.push(round);
//     //     for player in self.players.iter_mut() {
//     //         player.scores.push(0.0);
//     //     }
//     // }
//
//     pub fn update_score(
//         &mut self,
//         username: &str,
//         round: i32,
//         score: f32,
//     ) -> anyhow::Result<Vec<f32>> {
//         let Some(player) = self.players.iter_mut().find(|p| p.username == username) else {
//             anyhow::bail!("player {} is not found", username);
//         };
//         let Some(val) = player.scores.get_mut(round as usize) else {
//             anyhow::bail!("round {} is invalid", round);
//         };
//         *val = score;
//         Ok(player.scores.clone())
//     }
//
//     pub fn add_player(&mut self, username: String) {
//         // let scores = vec![0.0; self.rounds.len()];
//         self.players.push(Player {
//             scores,
//             username,
//             sender: None,
//         });
//     }
//
//     pub fn handle_buzz(&mut self, player: &str) {
//         if !self.buzz_queue.iter().any(|p| player == p.as_str()) {
//             self.buzz_queue.push_back(player.into())
//         }
//     }
//
//     // pub async fn handle_socket(&mut self, socket: WebSocket) {}
// }

#[derive(Debug, Clone)]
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

// impl From<GameState> for protocol::GameStateUpdate {
//     fn from(value: GameState) -> Self {
//         match value {
//             GameState::WaitingOnRoundStart => Self::WaitingOnRoundStart,
//             GameState::Listening { deadline, started } => Self::Listening {
//                 time_remaining_ms: deadline
//                     .duration_since(tokio::time::Instant::now())
//                     .as_millis() as i64,
//                 total_duration_ms: deadline.duration_since(started).as_millis() as i64,
//             },
//             GameState::Guessing {
//                 player,
//                 deadline,
//                 started,
//             } => Self::Guessing {
//                 player,
//                 time_remaining_ms: deadline
//                     .duration_since(tokio::time::Instant::now())
//                     .as_millis() as i64,
//                 total_duration_ms: deadline.duration_since(started).as_millis() as i64,
//             },
//             GameState::WaitingOnCorrectAnswer => Self::WaitingOnCorrectAnswer,
//         }
//     }
// }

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
}

// WaitingOnRoundStart -> Listening (Click New round button)
// Listening -> Guessing (Click Buzz)
// Guessing -> WaitingOnCorrectAnswer (time ran out OR end turn)

struct Game {
    receiver: tokio::sync::mpsc::Receiver<(GameEvent, String)>,
    state: GameState,
    players: Vec<Player>,
    rounds: Vec<spotify::Round>,
    buzz_queue: VecDeque<String>,
    buzzed_players: HashSet<String>,
    provider: SpotifyProvider,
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
    //     game.handle_event(event, player).await.unwrap();
    // }
    //     tokio::select! {
    //         () = tokio::time::sleep_until(deadline.unwrap()), if deadline.is_some() => {
    //             match game.state {
    //                 GameState::Listening { .. } =>
    //                     game.on_listening_finished().await,
    //                 GameState::Guessing { .. } => game.on_guessing_finished().await,
    //                 _ => unreachable!(),
    //             }
    //             // game.handle_deadline();
    //         },
    //         Some((event, player)) = game.receiver.recv() => {
    //             game.handle_event(event, player).await.unwrap();
    //         }
    //     }
    // }
    // tokio::time
    // tokio::select! {
    //     () = tokio::time::sleep_until(deadline.unwrap()), if deadline.is_some() => {
    //         match game.state {
    //             GameState::Listening { .. } =>
    //                 game.on_listening_finished().await,
    //             GameState::Guessing { .. } => game.on_guessing_finished().await,
    //             _ => unreachable!(),
    //         }
    //         // game.handle_deadline();
    //     },
    //     Some((event, player)) = game.receiver.recv() => {
    //         game.handle_event(event, player).await.unwrap();
    //     }
    // }
    // }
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
            let duration = tokio::time::Duration::from_secs(10);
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
            GameState::WaitingOnRoundStart => {
                protocol::GameStateUpdate::WaitingOnRoundStart {
                    last_round_answer: self.rounds.iter().last().map(|round| {
                        protocol::CorrectAnswer {
                            name: round.name(),
                            artist: round.artist(),
                        }
                    }),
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

    async fn handle_event(&mut self, event: GameEvent, player: String) -> anyhow::Result<()> {
        tracing::debug!(?event, ?player, "Precessing game event");
        match (&self.state, event) {
            (_, GameEvent::PlayerJoined { sender }) => {
                if let Some(player) = self.players.iter_mut().find(|p| p.username == player) {
                    player.sender = Some(sender);
                } else {
                    let scores = vec![0.0; self.rounds.len()];
                    self.players.push(Player {
                        scores,
                        username: player,
                        sender: Some(sender),
                    });
                }
                // let state_update = match self.state {
                //     GameState::WaitingOnRoundStart => {
                //         protocol::GameStateUpdate::WaitingOnRoundStart
                //     }
                //     GameState::Listening { deadline, started } => {
                //         protocol::GameStateUpdate::Listening {
                //             time_remainig_ms: deadline
                //                 .duration_since(tokio::time::Instant::now())
                //                 .as_millis() as i64,
                //             total_duration_ms: deadline.duration_since(started).as_millis() as i64,
                //         }
                //     }
                //     GameState::Guessing {
                //         ref player,
                //         deadline,
                //         started,
                //     } => protocol::GameStateUpdate::Guessing {
                //         player: player.clone(),
                //         time_remainig_ms: deadline
                //             .duration_since(tokio::time::Instant::now())
                //             .as_millis() as i64,
                //         total_duration_ms: deadline.duration_since(started).as_millis() as i64,
                //     },
                //     GameState::WaitingOnCorrectAnswer => todo!(),
                // };
                let client_game_state = self.client_game_state();
                self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                    client_game_state,
                ))
                .await;
            }

            (GameState::WaitingOnRoundStart, GameEvent::StartRound) => {
                let duration = tokio::time::Duration::from_secs(10);
                let round = self.provider.new_round(duration.as_millis() as i64).await?;
                self.rounds.push(round);
                self.buzzed_players.clear();

                let started = tokio::time::Instant::now();
                let deadline = started + duration;

                // let round = self.rounds.len() as i32;

                self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                    protocol::GameStateUpdate::Listening {
                        time_remaining_ms: duration.as_millis() as i64,
                        total_duration_ms: duration.as_millis() as i64,
                    },
                ))
                .await;

                self.state = GameState::Listening { deadline, started };
            }
            (GameState::Listening { .. }, GameEvent::Buzz) => {
                if self.buzzed_players.insert(player.clone()) {
                    self.buzz_queue.push_back(player);
                }
                self.provider.pause().await?;
                self.on_guessing_finished().await;
                // .pause()
                // .inspect_err(|e| tracing::error!(?e, "failed to pause"))
                // .ok();
            }
            (
                GameState::Guessing {
                    player: guessing_player,
                    ..
                },
                GameEvent::EndGuess,
            ) => {
                if guessing_player == &player {
                    self.on_guessing_finished().await;
                }
            }
            (GameState::Guessing { .. }, GameEvent::Buzz) => {
                if self.buzzed_players.insert(player.clone()) {
                    self.buzz_queue.push_back(player);
                }
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::Buzz) => {
                if self.buzzed_players.insert(player.clone()) {
                    self.buzz_queue.push_back(player);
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
                let round = self.rounds.last().unwrap();
                // let round.name()
                self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                    protocol::GameStateUpdate::WaitingOnRoundStart {
                        last_round_answer: Some(protocol::CorrectAnswer {
                            name: round.name(),
                            artist: round.artist(),
                        }),
                    },
                ))
                .await;
                self.state = GameState::WaitingOnRoundStart;
            }
            (state, event) => tracing::warn!(?state, ?event, "Unexpected event for this state"),
        }
        // while Some(event) = events.next().await {
        //     if event == StartRound {}
        // }
        Ok(())
    }

    async fn broadcast_packet(&mut self, packet: protocol::ClientBoundPacket) {
        // let message = axum::extract::ws::Message::Text(packet.to_json().into());
        let futures = self.players.iter_mut().map(|player| async {
            if let Some(sender) = player.sender.as_mut() {
                if let Err(e) = sender.send(packet.clone()).await {
                    tracing::error!(
                        ?e,
                        "Failed to send packet to player {}. Disconnecting",
                        player.username
                    );
                    player.sender = None;
                }
            }
        });
        futures::future::join_all(futures).await;
    }
}

pub mod spotify {
    use std::sync::Arc;

    use librespot::{
        connect::{ConnectConfig, LoadRequest, LoadRequestOptions, Spirc},
        core::{Session, SessionConfig, SpotifyId},
        discovery::Credentials,
        metadata::{Metadata, Playlist, Track},
        oauth::OAuthToken,
        playback::{
            audio_backend,
            config::{AudioFormat, PlayerConfig},
            mixer::{Mixer, MixerConfig, NoOpVolume, softmixer::SoftMixer},
            player::Player,
        },
    };
    use rand::{Rng, rng, seq::IndexedRandom};
    use serde::{Deserialize, Serialize};
    use tracing::info;

    #[derive(Debug, Deserialize, Serialize)]
    pub struct SpotifySecrets {
        client_id: String,
        client_secret: String,
        token: Option<String>,
    }

    pub struct SpotifyProvider {
        // spirc: Arc<Spirc>,
        // playlist: Arc<Playlist>,
        spirc: Spirc,
        playlist: Playlist,
        // tracks: Arc<[Track]>,
        session: Session,
    }

    pub struct Round {
        track: Track,
        /// Segment start timestamp in milliseconds
        start_ts: i64,
        /// Segment duration in milliseconds
        duration: i64,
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

        pub fn duration(&self) -> i64 {
            self.duration
        }
    }

    impl SpotifyProvider {
        pub async fn new(oauth_token: OAuthToken) -> anyhow::Result<Self> {
            let session_config = SessionConfig::default();
            let player_config = PlayerConfig::default();
            let audio_format = AudioFormat::default();
            let connect_config = ConnectConfig {
                name: "Guess the Song".to_string(),
                initial_volume: u16::MAX,
                ..ConnectConfig::default()
            };

            let credentials = Credentials::with_access_token(&oauth_token.access_token);
            let backend = audio_backend::find(None).unwrap();

            let session = Session::new(session_config, None);

            let player = Player::new(
                player_config,
                session.clone(),
                Box::new(NoOpVolume),
                move || backend(None, audio_format),
            );

            // TODO: when does the spirc_task complete?
            let (spirc, spirc_task) = Spirc::new(
                connect_config,
                session.clone(),
                credentials,
                player,
                Arc::new(SoftMixer::open(MixerConfig::default())?),
            )
            .await?;
            // tokio::spawn(spirc_task);
            tokio::spawn(async {
                spirc_task.await;
                tracing::error!("spirc task finished")
            });

            let playlist_uri = "spotify:playlist:37i9dQZF1DX1rVvRgjX59F";

            let id = SpotifyId::from_uri(playlist_uri)?;
            let playlist = Playlist::get(&session, &id).await?;
            Ok(Self {
                spirc,
                playlist,
                session,
            })
        }

        pub async fn set_playlist(&mut self, playlist_uri: &str) -> anyhow::Result<()> {
            let id = SpotifyId::from_uri(playlist_uri)?;
            let playlist = Playlist::get(&self.session, &id).await?;
            self.playlist = playlist;
            Ok(())
        }

        pub async fn new_round(&self, duration: i64) -> anyhow::Result<Round> {
            info!(self.playlist.length, "playlist length");
            let tracks = self.playlist.tracks().collect::<Vec<_>>();
            let track_id = tracks.choose(&mut rng()).unwrap();
            // tracks.shuffle(&mut rng());
            // for id in self.playlist.tracks() {
            // info!(name = track.name, artists);
            // }
            // let round = game.rounds.len();
            // let track = tracks[round];
            // let playlist_uri = "spotify:playlist:7dVO3ZZh1GhVSwNHmJi4ox";
            let start_ts = 5000;

            let track = Track::get(&self.session, track_id).await.unwrap();
            let start_ts = rng().random_range(0..track.duration - 10000) as i64;
            self.spirc.activate()?;
            self.spirc
                .load(LoadRequest::from_context_uri(
                    // context_uri,
                    // playlist_uri.into(),
                    // playlist_uri.into(),
                    track_id.to_uri().unwrap(),
                    LoadRequestOptions {
                        start_playing: true,
                        seek_to: start_ts as u32,
                        context_options: None,
                        playing_track: None,
                    },
                ))
                .inspect_err(|e| tracing::error!(?e, "load error"))?;

            Ok(Round {
                track,
                start_ts,
                duration,
            })
        }

        pub async fn replay(&self, round: &Round) -> anyhow::Result<()> {
            self.spirc.activate()?;
            self.spirc.load(LoadRequest::from_context_uri(
                round.track.id.to_uri().unwrap(),
                LoadRequestOptions {
                    start_playing: true,
                    seek_to: round.start_ts as u32,
                    context_options: None,
                    playing_track: None,
                },
            ))?;
            Ok(())
        }

        pub async fn pause(&self) -> anyhow::Result<()> {
            self.spirc
                .pause()
                .inspect_err(|e| tracing::error!(?e, "failed to pause"))?;

            // self.spirc.disconnect(true)?;
            // self.spirc.shutdown()?;
            // self.session.connect()
            // self.spirc.activate
            Ok(())
        }
    }
}
