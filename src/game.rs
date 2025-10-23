use std::collections::{HashMap, HashSet, VecDeque};

use crate::protocol;
use crate::spotify;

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
        buzzed_at: tokio::time::Duration,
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
    buzz_queue: VecDeque<(String, std::time::Instant)>,
    buzzed_players: HashSet<String>,
    provider: spotify::SpotifyProvider,
    settings: protocol::GameSettings,
}

#[derive(Clone)]
pub struct GameHandle {
    sender: tokio::sync::mpsc::Sender<(GameEvent, String)>,
}

impl GameHandle {
    pub fn new(provider: spotify::SpotifyProvider) -> Self {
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
        if let Some((player, buzzed_at)) = self.buzz_queue.pop_front() {
            let duration =
                tokio::time::Duration::from_millis(self.settings.guessing_duration_ms as u64);
            let started = tokio::time::Instant::now();
            let deadline = started + duration;
            let time_to_buzz = self
                .rounds
                .iter()
                .last()
                .map(|round| buzzed_at.duration_since(round.started_at()))
                .unwrap_or_default();
            self.broadcast_packet(protocol::ClientBoundPacket::UpdateGameState(
                protocol::GameStateUpdate {
                    params: protocol::GameStateParams::Guessing {
                        player: player.clone(),
                        time_remaining_ms: duration.as_millis() as i64,
                        total_duration_ms: duration.as_millis() as i64,
                        time_to_buzz_ms: time_to_buzz.as_millis() as i64,
                    },
                    round: self.rounds.len(),
                },
            ))
            .await;
            self.state = GameState::Guessing {
                player,
                started,
                deadline,
                buzzed_at: time_to_buzz,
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
                buzzed_at,
            } => protocol::GameStateParams::Guessing {
                player: player.clone(),
                time_remaining_ms: deadline
                    .duration_since(tokio::time::Instant::now())
                    .as_millis() as i64,
                total_duration_ms: deadline.duration_since(*started).as_millis() as i64,
                time_to_buzz_ms: buzzed_at.as_millis() as i64,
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
                self.handle_player_joined(username, sender).await;
            }
            (_, GameEvent::PlayerDisconnected) => {
                self.handle_player_disconnected(username).await;
            }
            (GameState::WaitingOnRoundStart, GameEvent::SubmitScore { score }) => {
                self.handle_submit_score(username, score).await;
            }
            (GameState::WaitingOnRoundStart, GameEvent::StartRound) => {
                self.handle_start_round(username).await;
            }
            (GameState::WaitingOnRoundStart, GameEvent::UpdateSettings { settings }) => {
                self.handle_setting_update(settings).await;
            }
            (GameState::Listening { .. }, GameEvent::Buzz) => {
                if self.buzzed_players.insert(username.clone()) {
                    self.buzz_queue
                        .push_back((username, std::time::Instant::now()));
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
                    self.buzz_queue
                        .push_back((username, std::time::Instant::now()));
                }
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::Buzz) => {
                if self.buzzed_players.insert(username.clone()) {
                    self.buzz_queue
                        .push_back((username, std::time::Instant::now()));
                }
                self.on_guessing_finished().await;
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::Replay) => {
                self.handle_replay().await?;
            }
            (GameState::WaitingOnCorrectAnswer, GameEvent::ShowAnswer) => {
                self.handle_show_answer(username).await;
            }
            (state, event) => tracing::warn!(?state, ?event, "Unexpected event for this state"),
        }
        Ok(())
    }

    async fn handle_submit_score(&mut self, username: String, score: f32) {
        let player = self
            .players
            .iter_mut()
            .find(|p| p.username == *username)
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

    async fn handle_replay(&mut self) -> Result<(), anyhow::Error> {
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
        Ok(())
    }

    async fn handle_show_answer(&mut self, username: String) {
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

    async fn handle_start_round(&mut self, username: String) {
        let player = self
            .players
            .iter_mut()
            .find(|p| p.username == *username)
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
            let round = self.provider.new_round(&self.settings).await.unwrap();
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

    async fn handle_setting_update(&mut self, settings: protocol::GameSettings) {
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
            self.provider
                .set_playback_speed(self.settings.speed)
                .unwrap();
            tracing::info!(playback_speed = settings.speed, "Playback speed changed");
            updated = true;
        }
        if self.settings.reverse != settings.reverse {
            self.settings.reverse = settings.reverse;
            self.provider.set_reverse(self.settings.reverse).unwrap();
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

    async fn handle_player_disconnected(&mut self, username: String) {
        let player = self
            .players
            .iter_mut()
            .find(|p| p.username == *username)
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

    async fn handle_player_joined(
        &mut self,
        username: String,
        sender: tokio::sync::mpsc::Sender<protocol::ClientBoundPacket>,
    ) {
        if let Some(idx) = self.players.iter().position(|p| p.username == *username) {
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
            .inspect_err(|e| tracing::warn!(?e, "Failed to send packet to player {}", username))
            .ok();

        let client_game_state = self.client_game_state();
        sender
            .send(protocol::ClientBoundPacket::UpdateGameState(
                client_game_state,
            ))
            .await
            .inspect_err(|e| tracing::warn!(?e, "Failed to send packet to player {}", username))
            .ok();

        sender
            .send(protocol::ClientBoundPacket::UpdateSettings(
                self.settings.clone(),
            ))
            .await
            .inspect_err(|e| tracing::warn!(?e, "Failed to send packet to player {}", username))
            .ok();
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
