use game::RoomState;
use librespot::{
    connect::{ConnectConfig, LoadRequest, LoadRequestOptions, Spirc},
    core::{SpotifyId, authentication::Credentials, config::SessionConfig, session::Session},
    metadata::{Metadata, Playlist, Track},
    oauth::OAuthClientBuilder,
    playback::{
        audio_backend,
        config::{AudioFormat, PlayerConfig},
        mixer::{Mixer, MixerConfig, NoOpVolume, softmixer::SoftMixer},
        player::Player,
    },
};
use protocol::StartRound;
use rand::{
    rng,
    seq::{IndexedRandom, SliceRandom},
};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tokio::join;
use tower_http::services::ServeDir;
use tracing::info;

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    expires_in: i64,
}

#[derive(Debug, Deserialize, Serialize)]
struct SpotifySecrets {
    client_id: String,
    client_secret: String,
    token: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Secrets {
    spotify: SpotifySecrets,
}

fn load_secrets() -> anyhow::Result<Secrets> {
    let data = std::fs::read_to_string("Secrets.toml")?;
    let secrets = toml::from_str::<Secrets>(&data)?;
    Ok(secrets)
}

fn update_secrets(secrets: &Secrets) -> anyhow::Result<()> {
    let toml = toml::to_string(secrets)?;
    std::fs::write("Secrets.toml", toml)?;
    Ok(())
}

// async fn get_access_token(secrets: &SpotifySecrets) -> anyhow::Result<String> {
//     let url = "https://accounts.spotify.com/api/token";
//
//     let response = reqwest::Client::new()
//         .post(url)
//         // .headers(headers)
//         .form(&[
//             ("grant_type", "client_credentials"),
//             ("client_id", &secrets.client_id),
//             ("client_secret", &secrets.client_secret),
//         ])
//         .send()
//         .await?;
//
//     let token_response = serde_json::from_str::<TokenResponse>(&response.text().await?)?;
//     println!("{:?}", token_response);
//     Ok(token_response.access_token)
// }

use axum::{
    Router,
    extract::{
        ConnectInfo, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::{Html, IntoResponse},
    routing::{get, post},
};
use futures::{
    sink::SinkExt,
    stream::{SplitSink, SplitStream, StreamExt},
};
use std::{collections::HashMap, net::SocketAddr, sync::Mutex};
use tokio::sync::mpsc;
use uuid::Uuid;

pub mod game;
pub mod protocol;

#[derive(Clone)]
struct AppState {
    // room: Arc<Mutex<Room>>,
    // room: Arc<Mutex<RoomState>>,
    room: Arc<Mutex<RoomState>>,
    clients: Arc<Mutex<Vec<mpsc::UnboundedSender<protocol::ClientBoundPacket>>>>,
    spirc: Arc<Spirc>,
    playlist: Arc<Playlist>,
    // tracks: Arc<[Track]>,
    session: Session,
}

#[derive(Debug, PartialEq)]
enum ClientState {
    Connected,
    Joined { username: String },
}

impl AppState {
    async fn handle_socket(self, stream: WebSocket, remote: SocketAddr) {
        tracing::info!(%remote, "ws client connected");
        let mut client_state = ClientState::Connected;
        let (mut sender_ws, mut receiver_ws) = stream.split();
        let (this_client_tx, mut this_client_rx) =
            mpsc::unbounded_channel::<protocol::ClientBoundPacket>();

        tokio::spawn(async move {
            while let Some(msg) = this_client_rx.recv().await {
                let json = serde_json::to_string(&msg).unwrap();
                info!(?msg, "sending");
                if sender_ws.send(Message::Text(json.into())).await.is_err() {
                    break;
                }
            }
        });

        while let Some(Ok(msg)) = receiver_ws.next().await {
            info!(?msg, "msg");
            match msg {
                Message::Text(json) => {
                    let Ok(packet) =
                        serde_json::from_str::<protocol::ServerBoundPacket>(json.as_str())
                    else {
                        tracing::warn!(?json, "failed to parse packet");
                        return;
                    };
                    info!(?packet, "packet received");

                    let mut game = self.room.lock().unwrap();
                    let mut clients = self.clients.lock().unwrap();

                    if let protocol::ServerBoundPacket::Join(ref join) = packet
                        && ClientState::Connected == client_state
                    {
                        clients.push(this_client_tx.clone());
                        game.add_player(join.username.clone());
                        for client in clients.iter_mut() {
                            let packet = protocol::PlayerJoined {
                                username: join.username.clone(),
                            };
                            client
                                .send(protocol::ClientBoundPacket::PlayerJoined(packet))
                                .unwrap();
                        }
                        client_state = ClientState::Joined {
                            username: join.username.clone(),
                        }
                    } else if let ClientState::Joined { username } = &client_state {
                        match packet {
                            protocol::ServerBoundPacket::Buzz(_) => {
                                self.spirc
                                    .pause()
                                    .inspect_err(|e| tracing::error!(?e, "failed to pause"))
                                    .ok();
                                for client in clients.iter_mut() {
                                    let ts = std::time::SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .expect("system time before unix epoch")
                                        .as_millis()
                                        as i64;
                                    let packet = protocol::PlayerBuzzed {
                                        username: username.clone(),
                                        timestamp: ts,
                                    };
                                    client
                                        .send(protocol::ClientBoundPacket::PlayerBuzzed(packet))
                                        .unwrap();
                                }
                            }
                            protocol::ServerBoundPacket::SubmitScore(submit_score) => {
                                match game.update_score(
                                    &submit_score.player,
                                    submit_score.round,
                                    submit_score.score,
                                ) {
                                    Ok(scores) => {
                                        for client in clients.iter_mut() {
                                            let packet = protocol::UpdateScore {
                                                score: scores.clone(),
                                                player: submit_score.player.clone(),
                                            };
                                            client
                                                .send(protocol::ClientBoundPacket::UpdateScore(
                                                    packet,
                                                ))
                                                .unwrap();
                                        }
                                    }
                                    Err(e) => tracing::error!(%e),
                                }
                            }
                            protocol::ServerBoundPacket::StartRound(start_round) => {
                                info!(self.playlist.length, "playlist length");
                                let mut tracks = self.playlist.tracks().collect::<Vec<_>>();
                                let track = tracks.choose(&mut rng()).unwrap();
                                // tracks.shuffle(&mut rng());
                                // for id in self.playlist.tracks() {
                                // let track = Track::get(&self.session, id).await.unwrap();
                                // let artists = track
                                //     .artists
                                //     .iter()
                                //     .map(|a| a.name.as_str())
                                //     .collect::<Vec<_>>();
                                // let artists = artists.join(",");
                                // info!(name = track.name, artists);
                                // }
                                // let round = game.rounds.len();
                                // let track = tracks[round];
                                let playlist_uri = "spotify:playlist:7dVO3ZZh1GhVSwNHmJi4ox";
                                self.spirc.activate().unwrap();
                                self.spirc
                                    .load(LoadRequest::from_context_uri(
                                        // context_uri,
                                        // playlist_uri.into(),
                                        // playlist_uri.into(),
                                        track.to_uri().unwrap(),
                                        LoadRequestOptions {
                                            start_playing: true,
                                            seek_to: 5000,
                                            context_options: None,
                                            playing_track: None,
                                        },
                                    ))
                                    .unwrap();

                                let round = game.rounds.len();
                                game.new_round();
                                for client in clients.iter_mut() {
                                    let packet = protocol::RoundStart {
                                        round: round as i32,
                                    };
                                    client
                                        .send(protocol::ClientBoundPacket::RoundStart(packet))
                                        .unwrap();
                                }
                            }
                            protocol::ServerBoundPacket::PlayerGuessed(player_guessed) => {}
                            _ => {}
                        }
                    } else {
                        tracing::warn!(?packet, ?client_state, "unexpected packet in client state")
                    }
                }
                Message::Ping(bytes) => info!(?bytes, "got ping from client ws"),
                Message::Close(close_frame) => {
                    tracing::info!(%remote, ?close_frame, "connection closed")
                }
                packet => tracing::warn!(?packet, "unexpected packet"),
            }
        }
    }
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    info!(%remote, "ws handler");
    // ws.on_upgrade(|socket| handle_socket(socket, state))
    ws.on_upgrade(move |socket| state.handle_socket(socket, remote))
}

#[derive(Debug)]
enum GameState {
    WaitingOnRoundStart,
    Listening,
    Guessing { player: String },
    WaitingOnCorrectAnswer,
}

#[derive(Debug)]
enum GameStateUpdate {
    StartRound,
    Buzz,
    Replay,
    EndGuess,
    ShowAnswer,
}

// WaitingOnRoundStart -> Listening (Click New round button)
// Listening -> Guessing (Click Buzz)
// Guessing -> WaitingOnCorrectAnswer (time ran out OR end turn)

struct Game {
    state: GameState,
    receiver: tokio::sync::mpsc::Receiver<GameStateUpdate>,
}

#[derive(Clone)]
struct GameHandle {
    sender: tokio::sync::mpsc::Sender<GameStateUpdate>,
}

impl GameHandle {
    pub fn new() -> Self {
        let (sender, receiver) = tokio::sync::mpsc::channel(8);
        let game = Game {
            state: GameState::WaitingOnRoundStart,
            receiver,
        };
        tokio::spawn(run_game_loop(game));

        Self { sender }
    }
}

async fn run_game_loop(mut game: Game) {
    while let Some(event) = game.receiver.recv().await {
        game.handle_event(event).await.unwrap();
    }
}

impl Game {
    async fn handle_event(&mut self, event: GameStateUpdate) -> anyhow::Result<()> {
        // let mut state = GameState::WaitingOnRoundStart;
        // let event = GameStateUpdate::StartRound;
        match (&self.state, &event) {
            (GameState::WaitingOnRoundStart, GameStateUpdate::StartRound) => {
                self.state = GameState::Listening;
            }
            // (GameState::WaitingOnRoundStart, event) => {
            //     tracing::warn!(?event, "Unexpected event while waiting on round to start")
            // }
            // (GameState::Listening, GameStateUpdate::StartRound) => todo!(),
            (GameState::Listening, GameStateUpdate::Buzz) => todo!(),
            (GameState::Guessing { player }, GameStateUpdate::EndGuess) => todo!(),
            (GameState::Guessing { player }, GameStateUpdate::Buzz) => todo!(),
            (GameState::WaitingOnCorrectAnswer, GameStateUpdate::Buzz) => todo!(),
            (GameState::WaitingOnCorrectAnswer, GameStateUpdate::Replay) => todo!(),
            (GameState::WaitingOnCorrectAnswer, GameStateUpdate::ShowAnswer) => todo!(),
            _ => tracing::warn!(
                ?self.state,
                ?event,
                "Unexpected event while waiting on round to start"
            ),
        }
        // while Some(event) = events.next().await {
        //     if event == StartRound {}
        // }
        Ok(())
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let mut secrets = load_secrets()?;
    let oauth_token = if let Some(refresh_token) = secrets.spotify.token {
        let client = OAuthClientBuilder::new(
            &secrets.spotify.client_id,
            "http://127.0.0.1:8080/spotify_callback",
            vec!["streaming"],
        )
        .build()?;
        let token = client.refresh_token_async(&refresh_token).await?;
        secrets.spotify.token = Some(token.refresh_token.clone());
        update_secrets(&secrets)?;
        token
    } else {
        let client = OAuthClientBuilder::new(
            &secrets.spotify.client_id,
            "http://127.0.0.1:8080/spotify_callback",
            vec!["streaming"],
        )
        .open_in_browser()
        .build()?;
        let token = client.get_access_token_async().await?;
        secrets.spotify.token = Some(token.refresh_token.clone());
        update_secrets(&secrets)?;
        token
    };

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
    .await
    .unwrap();

    let playlist_uri = "spotify:playlist:7dVO3ZZh1GhVSwNHmJi4ox";
    let id = SpotifyId::from_uri(playlist_uri)?;
    let playlist = Playlist::get(&session, &id).await?;

    let game = GameHandle::new();

    let state = AppState {
        room: Arc::new(Mutex::new(RoomState::default())),
        clients: Arc::new(Mutex::new(Vec::default())),
        spirc: Arc::new(spirc),
        playlist: Arc::new(playlist),
        // tracks: Arc::new(tracks),
        session: session.clone(),
    };

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .fallback_service(ServeDir::new("frontend/dist"))
        .with_state(state.clone());

    join!(spirc_task, async move {
        // let album = Album::get(&session, &SpotifyId::from_uri(&context_uri).unwrap())
        //     .await
        //     .unwrap();
        // let playlist_uri = "spotify:playlist:7dVO3ZZh1GhVSwNHmJi4ox?si=8d04a5ca1990434e";
        // let playlist_uri = "7dVO3ZZh1GhVSwNHmJi4ox";
        // let playlist = Playlist::get(&session, &SpotifyId::from_base62(playlist_uri).unwrap())
        //     .await
        //     .unwrap();
        //

        // let playlist = Playlist::"7dVO3ZZh1GhVSwNHmJi4ox?si=8d04a5ca1990434e";
        // let tracks = album
        //     .tracks()
        //     .map(|track_id| {
        //         let mut track = TrackRef::new();
        //         track.set_gid(Vec::from(track_id.to_raw()));
        //         track
        //     })
        //     .collect();

        // println!(
        //     "Playing album: {} by {}",
        //     &album.name,
        //     album
        //         .artists
        //         .first()
        //         .map_or("unknown", |artist| &artist.name)
        // );

        let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Ok(())
}

// #[tokio::main]
// async fn main() {
//     tracing_subscriber::fmt::init();
//
//     let state = AppState {
//         room: Arc::new(Mutex::new(RoomState::default())),
//         clients: Arc::new(Mutex::new(Vec::default())),
//     };
//
//     let app = Router::new()
//         .route("/", get(room_page))
//         .route("/ws", get(ws_handler))
//         .with_state(state);
//
//     let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
//     axum::serve(
//         listener,
//         app.into_make_service_with_connect_info::<SocketAddr>(),
//     )
//     .await
//     .unwrap();
// }
//
