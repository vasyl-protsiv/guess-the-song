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
                    let round = self
                        .provider
                        .new_round(self.settings.listening_duration_ms as i32)
                        .await?;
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
    use librespot::{
        core::{
            Session, SessionConfig, SpotifyId,
            cache::Cache,
        },
        discovery::Credentials,
        metadata::{Metadata, Playlist, Track},
        oauth::OAuthToken,
        playback::{
            audio_backend,
            config::{AudioFormat, PlayerConfig},
            mixer::NoOpVolume,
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
        player: Arc<Player>,
        // spirc: Spirc,
        playlist: Playlist,
        session: Session,
        cover_cache: cover_cache::CoverCacheHandle,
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

            let backend = audio_backend::find(None).unwrap();
            let session = Session::new(SessionConfig::default(), Some(cache));
            session.connect(credentials, true).await?;

            let player = Player::new(
                PlayerConfig::default(),
                session.clone(),
                Box::new(NoOpVolume),
                move || backend(None, AudioFormat::default()),
            );

            let mut player_events = player.get_player_event_channel();
            tokio::spawn(async move {
                while let Some(event) = player_events.recv().await {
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
            Ok(uri.into())
        }

        pub async fn new_round(&mut self, duration: i32) -> anyhow::Result<Round> {
            self.update_session().await?;
            info!(self.playlist.length, "playlist length");
            let tracks = self.playlist.tracks().collect::<Vec<_>>();

            let mut track = None;
            for _ in 0..5 {
                let track_id = tracks.choose(&mut rng()).unwrap();
                track = Track::get(&self.session, track_id).await.ok();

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
                anyhow::bail!("Failed to choose valid track")
            };

            let album_cover_id = track.album.covers.0[0].id;
            let key = format!("{album_cover_id}.png");
            self.cover_cache
                .store_spotify(key.clone(), album_cover_id, self.session.clone())
                .await?;
            let duration = i32::min(duration, track.duration);
            let start_ts = rng().random_range(0..=duration) as i64;

            self.player.load(track.id, true, start_ts as u32);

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
            Ok(())
        }

        pub async fn pause(&mut self) -> anyhow::Result<()> {
            self.update_session().await?;
            self.player.pause();
            Ok(())
        }
    }
}
