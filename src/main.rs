use librespot::{
    connect::{ConnectConfig, LoadRequest, LoadRequestOptions, Spirc},
    core::{
        authentication::Credentials, config::SessionConfig, session::Session, spotify_id::SpotifyId,
    },
    discovery::DeviceType,
    metadata::{Album, Metadata},
    oauth::{OAuthClientBuilder, get_access_token},
    playback::{
        audio_backend,
        config::{AudioFormat, PlayerConfig},
        mixer::{Mixer, MixerConfig, NoOpVolume, softmixer::SoftMixer},
        player::Player,
    },
};
use std::env;
use std::sync::Arc;
use tokio::join;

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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let secrets = load_secrets()?;
    // let token = get_access_token(&secrets.spotify).await?;
    // println!("token: {}", token);
    // let token = get_access_token(
    //     &secrets.spotify.client_id,
    //     "http://127.0.0.1:8080/spotify_callback",
    //     vec!["streaming"],
    // )?;
    // let client = OAuthClientBuilder::new(
    //     &secrets.spotify.client_id,
    //     "http://127.0.0.1:8080/spotify_callback",
    //     vec!["streaming"],
    // )
    // .open_in_browser()
    // .build()?;
    // let access_token = client.get_access_token()?.access_token;
    // dbg!(&access_token);
    let session_config = SessionConfig::default();
    let player_config = PlayerConfig::default();
    let audio_format = AudioFormat::default();
    let connect_config = ConnectConfig {
        name: "Guess the Song".to_string(),
        initial_volume: u16::MAX,
        ..ConnectConfig::default()
    };

    let context_uri = String::from("spotify:album:30Perjew8HyGkdSmqguYyg");

    let credentials = Credentials::with_access_token(&access_token);
    let backend = audio_backend::find(None).unwrap();
    dbg!(backend);

    println!("Connecting...");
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

    join!(spirc_task, async {
        let album = Album::get(&session, &SpotifyId::from_uri(&context_uri).unwrap())
            .await
            .unwrap();
        // let tracks = album
        //     .tracks()
        //     .map(|track_id| {
        //         let mut track = TrackRef::new();
        //         track.set_gid(Vec::from(track_id.to_raw()));
        //         track
        //     })
        //     .collect();

        println!(
            "Playing album: {} by {}",
            &album.name,
            album
                .artists
                .first()
                .map_or("unknown", |artist| &artist.name)
        );

        spirc.activate().unwrap();

        spirc
            .load(LoadRequest::from_context_uri(
                context_uri,
                LoadRequestOptions {
                    start_playing: true,
                    seek_to: 0,
                    context_options: None,
                    playing_track: None,
                },
            ))
            .unwrap();
        // spirc
        //     .load(rcLoadCommand {
        //         context_uri,
        //         start_playing: true,
        //         shuffle: false,
        //         repeat: false,
        //         playing_track_index: 0, // the index specifies which track in the context starts playing, in this case the first in the album
        //         tracks,
        //     })
        // .unwrap();
        // spirc.set_volume(volume)
    });
    Ok(())
}
