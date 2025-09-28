use std::collections::{HashMap, HashSet, VecDeque};

use spotify::SpotifyProvider;

use crate::protocol;

#[derive(Default)]
pub struct Player {
    pub scores: Vec<f32>,
    pub username: String,
    sender: Option<tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>>,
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
}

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
            state: GameState::WaitingOnRoundStart { round: 0 },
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

    pub async fn submit_score(&self, player: String, score: f32) -> anyhow::Result<()> {
        self.sender
            .send((GameEvent::SubmitScore { score }, player))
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
        tracing::debug!(?event, ?username, "Precessing game event");
        match (&self.state, event) {
            (_, GameEvent::PlayerJoined { sender }) => {
                if let Some(player) = self.players.iter_mut().find(|p| p.username == username) {
                    player.sender = Some(sender.clone());
                } else {
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdateScoreBoard(
                        protocol::UpdateScoreBoard([(username.clone(), Vec::new())].into()),
                    ))
                    .await;

                    let scores = vec![0.0; self.rounds.len()];
                    self.players.push(Player {
                        scores,
                        username,
                        sender: Some(sender.clone()),
                    });
                }

                let client_game_state = self.client_game_state();
                sender
                    .send(protocol::ClientBoundPacket::UpdateGameState(
                        client_game_state,
                    ))
                    .await
                    .ok();

                let scoreboard = self
                    .players
                    .iter()
                    .map(|p| {
                        let scores = p
                            .scores
                            .iter()
                            .copied()
                            .enumerate()
                            .filter(|(_, s)| *s != 0.0)
                            .collect::<Vec<_>>();
                        (p.username.clone(), scores)
                    })
                    .collect::<HashMap<_, _>>();
                sender
                    .send(protocol::ClientBoundPacket::UpdateScoreBoard(
                        protocol::UpdateScoreBoard(scoreboard),
                    ))
                    .await
                    .ok();
                // for player in &self.players {
                //     sender
                //         .send(protocol::ClientBoundPacket::UpdateScore(
                //             protocol::UpdateScore {
                //                 score: player.scores.clone(),
                //                 player: player.username.clone(),
                //             },
                //         ))
                //         .await
                //         .ok();
                // }
            }
            (GameState::WaitingOnRoundStart { round }, GameEvent::SubmitScore { score }) => {
                let player = self
                    .players
                    .iter_mut()
                    .find(|p| p.username == username)
                    .unwrap();
                if let Some(current_score) = player.scores.last_mut() {
                    *current_score = score;
                    self.broadcast_packet(protocol::ClientBoundPacket::UpdateScoreBoard(
                        protocol::UpdateScoreBoard(
                            [(username, [(round - 1, score)].into())].into(),
                        ),
                    ))
                    .await;
                }
            }
            (GameState::WaitingOnRoundStart { round }, GameEvent::StartRound) => {
                let duration = tokio::time::Duration::from_secs(10);
                let round = self.provider.new_round(duration.as_millis() as i64).await?;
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

                self.state = GameState::Listening {
                    deadline,
                    started,
                };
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

                self.state = GameState::Listening {
                    deadline,
                    started,
                };
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::ShowAnswer) => {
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
            (state, event) => tracing::warn!(?state, ?event, "Unexpected event for this state"),
        }
        Ok(())
    }

    async fn broadcast_packet(&mut self, packet: protocol::ClientBoundPacket) {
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

    use crate::cover_cache;

    #[derive(Debug, Deserialize, Serialize)]
    pub struct SpotifySecrets {
        client_id: String,
        client_secret: String,
        token: Option<String>,
    }

    pub struct SpotifyProvider {
        spirc: Spirc,
        playlist: Playlist,
        session: Session,
        cover_cache: cover_cache::CoverCacheHandle,
    }

    pub struct Round {
        track: Track,
        /// Segment start timestamp in milliseconds
        start_ts: i64,
        /// Segment duration in milliseconds
        duration: i64,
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

        pub fn duration(&self) -> i64 {
            self.duration
        }
    }

    impl SpotifyProvider {
        pub async fn new(
            oauth_token: OAuthToken,
            cover_cache: cover_cache::CoverCacheHandle,
        ) -> anyhow::Result<Self> {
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

            let (spirc, spirc_task) = Spirc::new(
                connect_config,
                session.clone(),
                credentials,
                player,
                Arc::new(SoftMixer::open(MixerConfig::default())?),
            )
            .await?;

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
                cover_cache,
            })
        }

        pub async fn set_playlist(&mut self, playlist_uri: &str) -> anyhow::Result<()> {
            let id = SpotifyId::from_uri(playlist_uri)?;
            let playlist = Playlist::get(&self.session, &id).await?;
            self.playlist = playlist;
            Ok(())
        }

        pub fn session(&self) -> Session {
            self.session.clone()
        }

        // pub async fn download_album_cover(&mut self, image_id: FileId) -> anyhow::Result<Bytes> {
        //     let file = match self.album_cover_cache.entry(image_id) {
        //         Entry::Occupied(o) => o.into_mut(),
        //         Entry::Vacant(v) => {
        //             let file_value = self.session.spclient().get_image(&image_id).await?;
        //             v.insert(file_value)
        //         }
        //     };
        //     Ok(file.clone())
        // }

        pub async fn new_round(&self, duration: i64) -> anyhow::Result<Round> {
            info!(self.playlist.length, "playlist length");
            let tracks = self.playlist.tracks().collect::<Vec<_>>();
            let track_id = tracks.choose(&mut rng()).unwrap();
            let track = Track::get(&self.session, track_id).await.unwrap();
            let album_cover_id = track.album.covers.0[0].id;
            let key = format!("{}.png", album_cover_id);
            self.cover_cache
                .store_spotify(key.clone(), album_cover_id, self.session.clone())
                .await?;
            // let album_cover = self.session.spclient().get_image(&album_cover_id).await?;
            // let mut file = std::fs::File::create(album_cover_id.to_base16()?)?;
            // file.write_all(album_cover.as_ref())?;
            let start_ts = rng().random_range(0..track.duration - 10000) as i64;
            self.spirc.activate()?;
            self.spirc
                .load(LoadRequest::from_context_uri(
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
                album_cover: format!("/album_cover/{}", key),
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
            Ok(())
        }
    }
}
