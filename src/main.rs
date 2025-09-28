use axum::{
    Router,
    extract::{
        ConnectInfo, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::IntoResponse,
    routing::get,
};
use futures::{sink::SinkExt, stream::StreamExt};
use game::GameHandle;
use librespot::oauth::OAuthClientBuilder;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use tower_http::services::ServeDir;
use tracing::warn;

pub mod game;
pub mod protocol;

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

async fn handle_ws_connection(socket: WebSocket, game: game::GameHandle) -> anyhow::Result<()> {
    let (mut sender, mut receiver) = socket.split();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<protocol::ClientBoundPacket>(8);
    tokio::spawn(async move {
        while let Some(packet) = rx.recv().await {
            let json: String = packet.to_json();
            let message = axum::extract::ws::Message::Text(json.into());
            if sender.send(message).await.is_err() {
                break;
            }
        }
    });

    let mut username = None;
    while let Some(Ok(msg)) = receiver.next().await {
        if let Message::Text(json) = msg {
            tracing::debug!(%json, "Received packet");
            if let Ok(protocol::ServerBoundPacket::Join(join)) =
                serde_json::from_str::<protocol::ServerBoundPacket>(json.as_str())
            {
                username = Some(join.username.clone());
                game.join(join.username, tx).await?;
                break;
            } else {
                warn!(%json, "Received unexpected packet. Expected 'Join'");
            }
        }
    }

    let Some(username) = username else {
        tracing::debug!("Player has disconnected before providing username");
        return Ok(());
    };

    while let Some(Ok(msg)) = receiver.next().await {
        if let Message::Text(json) = msg {
            let Ok(packet) = serde_json::from_str::<protocol::ServerBoundPacket>(json.as_str())
            else {
                warn!(?json, "Received unexpected packet");
                continue;
            };
            match packet {
                protocol::ServerBoundPacket::Join(join) => {
                    warn!(
                        "Received unexpected join packet as '{}'. Player  has already joined as '{}'",
                        join.username, username
                    );
                }
                protocol::ServerBoundPacket::Buzz(_) => game.buzz(username.clone()).await?,
                protocol::ServerBoundPacket::SubmitScore(submit_score) => {
                    game.submit_score(username.clone(), submit_score.score)
                        .await?
                }
                protocol::ServerBoundPacket::StartRound(_) => {
                    game.start_round(username.clone()).await?
                }
                protocol::ServerBoundPacket::PlayerGuessed(_) => {
                    game.end_guess(username.clone()).await?
                }
                protocol::ServerBoundPacket::RequestReplay(_) => {
                    game.replay(username.clone()).await?
                }
                protocol::ServerBoundPacket::ShowAnswer(_) => {
                    game.show_answer(username.clone()).await?
                }
            }
        }
    }
    Ok(())
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    tracing::info!(%remote, "ws connected");
    ws.on_upgrade(async move |socket| handle_ws_connection(socket, state.game).await.unwrap())
}

async fn album_cover_handler(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> impl IntoResponse {
    tracing::info!(key, "Album cover requested");
    if let Some(bytes) = state.cover_cache.get(key).await {
        // Response::builder()
        //     .status(StatusCode::OK)
        //     .header(header::CONTENT_TYPE, "image/jpeg")
        //     .body(Bytes::from(bytes))

        return bytes.into_response();
    }
    axum::http::StatusCode::NOT_FOUND.into_response()
}

#[derive(Clone)]
struct AppState {
    game: GameHandle,
    cover_cache: cover_cache::CoverCacheHandle,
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

    let cover_cache = cover_cache::CoverCacheHandle::new();
    let spotify_provider =
        game::spotify::SpotifyProvider::new(oauth_token, cover_cache.clone()).await?;
    let game = game::GameHandle::new(spotify_provider);

    let state = AppState { game, cover_cache };

    // let spotify_api = Router::new()
    //     .route("album_cover/{file_id}", get(album_cover_handler))
    //     .with_state(spotify_provider.session());

    let app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/album_cover/{key}", get(album_cover_handler))
        // .nest("/spotify", spotify_api);
        // .route("/spotify/album_cover/{file_id}", get(
        .fallback_service(ServeDir::new("frontend/dist"))
        // .with_state(game.clone());
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();

    Ok(())
}

pub mod cover_cache {
    use std::collections::HashMap;

    use axum::body::Bytes;
    use librespot::core::{FileId, Session};
    use tokio::sync::{mpsc, oneshot};

    #[derive(Clone)]
    pub struct CoverCacheHandle {
        sender: mpsc::Sender<CoverCacheMessage>,
    }

    impl CoverCacheHandle {
        pub fn new() -> Self {
            let (sender, receiver) = tokio::sync::mpsc::channel(8);
            let cache = CoverCache {
                album_cover_cache: HashMap::new(),
                receiver,
            };
            tokio::spawn(start_cache(cache));

            Self { sender }
        }

        pub async fn store_spotify(
            &self,
            key: String,
            file_id: FileId,
            session: Session,
        ) -> anyhow::Result<()> {
            self.sender
                .send(CoverCacheMessage::StoreSpotify {
                    key,
                    session,
                    file_id,
                })
                .await?;
            Ok(())
        }

        pub async fn get(&self, key: String) -> Option<Bytes> {
            let (tx, rx) = oneshot::channel();
            self.sender
                .send(CoverCacheMessage::Get {
                    key,
                    respond_to: tx,
                })
                .await
                .ok()?;
            rx.await.ok()?
        }
    }

    enum CoverCacheMessage {
        StoreSpotify {
            key: String,
            session: Session,
            file_id: FileId,
        },
        Get {
            key: String,
            respond_to: oneshot::Sender<Option<Bytes>>,
        },
    }

    struct CoverCache {
        album_cover_cache: HashMap<String, Bytes>,
        receiver: mpsc::Receiver<CoverCacheMessage>,
    }

    async fn start_cache(mut cache: CoverCache) {
        while let Some(message) = cache.receiver.recv().await {
            match message {
                CoverCacheMessage::StoreSpotify {
                    key,
                    session,
                    file_id,
                } => {
                    cache
                        .download_spotify_album_cover(key, file_id, session)
                        .await
                }
                CoverCacheMessage::Get { key, respond_to } => {
                    respond_to.send(cache.get(&key)).ok();
                }
            }
        }
    }

    impl CoverCache {
        async fn download_spotify_album_cover(
            &mut self,
            key: String,
            image_id: FileId,
            session: Session,
        ) {
            tracing::info!(key, ?image_id, "Downloading album cover from spotify");
            if let std::collections::hash_map::Entry::Vacant(e) = self.album_cover_cache.entry(key)
            {
                match session.spclient().get_image(&image_id).await {
                    Ok(image) => {
                        e.insert(image);
                    }
                    Err(e) => tracing::error!(?e, "Failed to download spotify album cover"),
                }
            }
        }

        fn get(&self, key: &str) -> Option<Bytes> {
            self.album_cover_cache.get(key).cloned()
        }

        // async fn download_album_cover(
        //     &mut self,
        //     key: String,
        //     func: impl AsyncFnOnce() -> anyhow::Result<Bytes>,
        // ) -> anyhow::Result<Bytes> {
        //     let file = match self.album_cover_cache.entry(key) {
        //         Entry::Occupied(o) => o.into_mut(),
        //         Entry::Vacant(v) => {
        //             let file_value = func().await?;
        //             v.insert(file_value)
        //         }
        //     };
        //     Ok(file.clone())
        // }
    }
}
