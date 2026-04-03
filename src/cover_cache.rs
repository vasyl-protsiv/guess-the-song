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

impl Default for CoverCacheHandle {
    fn default() -> Self {
        Self::new()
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
        if let std::collections::hash_map::Entry::Vacant(e) = self.album_cover_cache.entry(key) {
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
}
