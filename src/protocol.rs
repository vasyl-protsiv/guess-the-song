use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug)]
pub struct Join {
    pub username: String,
}

#[derive(Deserialize, Debug)]
pub struct SubmitScore {
    pub score: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct GameSettings {
    pub playlist_url: String,
    pub listening_duration: f32,
    pub guessing_duration: f32,
    pub speed: f32,
    pub reverse: bool,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackCommand {
    Play,
    Pause,
    Seek(f32),
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerBoundPacket {
    Join(Join),
    Buzz,
    SubmitScore(SubmitScore),
    StartRound,
    PlayerGuessed,
    RequestReplay,
    ShowAnswer,
    UpdateSettings(GameSettings),
    PlaybackCommand(PlaybackCommand),
}

#[derive(Clone, Serialize, Debug)]
pub struct PlayerUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scores: Option<Vec<(usize, f32)>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
}

#[derive(Clone, Serialize, Debug)]
pub struct UpdatePlayers(pub HashMap<String, PlayerUpdate>);

#[derive(Clone, Serialize, Debug)]
pub struct CorrectAnswer {
    pub name: String,
    pub artist: String,
    pub album_cover_url: Option<String>,
    pub segment_start: f32,
    pub segment_duration: f32,
    pub track_duration: f32,
}

#[derive(Clone, Serialize, Debug)]
#[serde(tag = "state", content = "params", rename_all = "snake_case")]
pub enum GameStateParams {
    WaitingOnRoundStart {
        last_round_answer: Option<CorrectAnswer>,
    },
    Listening {
        time_remaining: f32,
        total_duration: f32,
    },
    Guessing {
        player: String,
        time_remaining: f32,
        total_duration: f32,
        time_to_buzz: f32,
    },
    WaitingOnCorrectAnswer,
}

#[derive(Clone, Serialize, Debug)]
pub struct GameStateUpdate {
    #[serde(flatten)]
    pub params: GameStateParams,
    pub round: usize,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    Playing,
    Paused,
}

#[derive(Clone, Serialize, Debug)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientBoundPacket {
    UpdatePlayers(UpdatePlayers),
    UpdateGameState(GameStateUpdate),
    UpdateSettings(GameSettings),
    PlaybackState { state: PlaybackState, position: f32 },
}

impl ClientBoundPacket {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap()
    }
}
