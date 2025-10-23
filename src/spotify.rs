use std::sync::Arc;

use crate::{audio::AudioThread, cover_cache};
use anyhow::Context;
use librespot::{
    core::{Session, SessionConfig, SpotifyId, cache::Cache},
    discovery::Credentials,
    metadata::{Album, Artist, Metadata, Playlist, Track},
    oauth::OAuthToken,
    playback::{
        audio_backend,
        config::PlayerConfig,
        mixer::NoOpVolume,
        player::{Player, PlayerEvent},
    },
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
    started_at: std::time::Instant,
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

    pub fn started_at(&self) -> std::time::Instant {
        self.started_at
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
            started_at: std::time::Instant::now(),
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
        let buffer = crate::audio::decode_sound("media/buzz.wav")?;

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
