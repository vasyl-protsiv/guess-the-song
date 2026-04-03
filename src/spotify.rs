use std::{
    io::{self, Seek},
    time::Duration,
};

use crate::cover_cache;
use anyhow::{Context, bail};
use librespot::{
    core::{Session, SessionConfig, SpotifyUri, cache::Cache},
    discovery::Credentials,
    metadata::{Album, Artist, Metadata, Playlist, Track},
    oauth::OAuthToken,
};
use rand::{Rng, rng, seq::SliceRandom};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct SpotifySecrets {
    client_id: String,
    client_secret: String,
    token: Option<String>,
}

pub struct SpotifyProvider {
    playlist: Playlist,
    shuffle_order: Vec<SpotifyUri>,
    session: Session,
    cover_cache: cover_cache::CoverCacheHandle,
}

pub struct Round {
    track: Track,
    /// Segment start timestamp in milliseconds
    start_ts: u32,
    /// Segment duration in milliseconds
    duration: u32,
    album_cover: String,
    started_at: std::time::Instant,
    session: Session,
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

    pub fn duration(&self) -> f32 {
        self.duration as f32 / 1000.0
    }

    pub fn started_at(&self) -> std::time::Instant {
        self.started_at
    }

    pub fn start_ts(&self) -> f32 {
        self.start_ts as f32 / 1000.0
    }

    pub fn track_duration(&self) -> f32 {
        self.track.duration as f32 / 1000.0
    }

    pub async fn get_stream(
        &self,
    ) -> anyhow::Result<impl symphonia::core::io::MediaSource + use<>> {
        get_stream(self.session.clone(), self.track.id.clone()).await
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

        let session = Session::new(SessionConfig::default(), Some(cache));
        session.connect(credentials, true).await?;

        let playlist_uri = "spotify:playlist:37i9dQZF1DX1rVvRgjX59F";
        let id = SpotifyUri::from_uri(playlist_uri)?;
        let playlist = Playlist::get(&session, &id).await?;

        Ok(Self {
            playlist,
            session,
            cover_cache,
            shuffle_order: Vec::new(),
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

        let id = SpotifyUri::from_uri(uri)?;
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

        let id = SpotifyUri::from_uri(uri)?;
        let artist = Artist::get(&self.session, &id).await?;

        let mut all_tracks = Vec::new();

        for album_id in artist.albums_current().chain(artist.singles_current()) {
            let album = Album::get(&self.session, album_id).await?;
            let mut tracks = album.tracks().cloned().collect();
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
            self.shuffle_order = self.playlist.tracks().cloned().collect();
            self.shuffle_order.shuffle(&mut rng());
        }

        let mut track = None;
        while let Some(track_id) = self.shuffle_order.pop() {
            // let track_id = SpotifyUri::from_uri("spotify:track:60wTHSJ0PxxwZDiSLiFaQX").unwrap();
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
            (settings.listening_duration * 1000.0 * settings.speed).ceil() as i32;
        let real_segment_duration = real_segment_duration.min(track.duration);
        let start_ts = rng().random_range(0..=track.duration - real_segment_duration) as u32;

        Ok(Round {
            track,
            start_ts,
            duration: real_segment_duration as u32,
            album_cover: format!("/album_cover/{key}"),
            started_at: std::time::Instant::now(),
            session: self.session.clone(),
        })
    }

}

async fn get_stream(session: Session, track_uri: SpotifyUri) -> anyhow::Result<SpotifyOggSource> {
    use librespot::audio::*;
    use librespot::metadata::audio::*;
    let audio_item = AudioItem::get_file(&session, track_uri.clone()).await?;
    let SpotifyUri::Track { id: track_id } = track_uri else {
        bail!("expected track uri");
    };
    let file_id = audio_item
        .files
        .get(&AudioFileFormat::OGG_VORBIS_160)
        .ok_or_else(|| anyhow::anyhow!("too bad"))?;

    let encrypted_file = AudioFile::open(&session, *file_id, 160 * 1024 / 8).await?;

    tracing::info!("got encrypted file");
    let mut audio_key = None;
    const RETRIES_COUNT: u32 = 5;
    for attempt in 1..=RETRIES_COUNT {
        match session.audio_key().request(track_id, *file_id).await {
            Ok(key) => {
                tracing::info!("got audio key");
                audio_key = Some(key);
                break;
            }
            Err(e) => {
                tracing::warn!("Attempt {}: Failed to get audio key: {}", attempt, e);
                if attempt != RETRIES_COUNT {
                    tokio::time::sleep(Duration::from_secs_f32(2.0)).await;
                }
            }
        };
    }
    if audio_key.is_none() {
        tracing::error!("Failed to get audio key");
    }
    let bytes = encrypted_file.get_stream_loader_controller().unwrap().len();
    let mut decrypted_file = AudioDecrypt::new(audio_key, encrypted_file);
    tracing::info!("got decrypted file");
    assert_eq!(
        decrypted_file.seek(std::io::SeekFrom::Start(SPOTIFY_OGG_HEADER_END))?,
        SPOTIFY_OGG_HEADER_END
    );
    Ok(SpotifyOggSource {
        inner: decrypted_file,
        bytes: bytes as u64 - SPOTIFY_OGG_HEADER_END,
    })
}

struct SpotifyOggSource {
    inner: librespot::audio::AudioDecrypt<librespot::audio::AudioFile>,
    bytes: u64,
}
const SPOTIFY_OGG_HEADER_END: u64 = 0xa7;

impl io::Read for SpotifyOggSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl io::Seek for SpotifyOggSource {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        tracing::info!(pos = ?pos, "Seeking");
        let new_inner_pos = match pos {
            io::SeekFrom::Start(n) => self.inner.seek(io::SeekFrom::Start(
                n.saturating_add(SPOTIFY_OGG_HEADER_END),
            ))?,
            io::SeekFrom::Current(n) => self.inner.seek(io::SeekFrom::Current(n))?,
            io::SeekFrom::End(n) => self.inner.seek(io::SeekFrom::End(n))?,
        };

        if new_inner_pos < SPOTIFY_OGG_HEADER_END {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the beginning of the ogg stream",
            ))
        } else {
            Ok(new_inner_pos - SPOTIFY_OGG_HEADER_END)
        }
    }
}

impl symphonia::core::io::MediaSource for SpotifyOggSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.bytes - SPOTIFY_OGG_HEADER_END)
    }
}
