use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
pub struct Join {
    pub username: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Buzz;

#[derive(Serialize, Deserialize, Debug)]
pub struct SubmitScore {
    pub score: f32,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PlayerGuessed;

#[derive(Serialize, Deserialize, Debug)]
pub struct StartRound;

#[derive(Serialize, Deserialize, Debug)]
pub struct RequestReplay;

#[derive(Serialize, Deserialize, Debug)]
pub struct ShowAnswer;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct GameSettings {
    pub playlist_url: String,
    pub listening_duration_ms: i64,
    pub guessing_duration_ms: i64,
    pub speed: f32,
    pub reverse: bool,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerBoundPacket {
    Join(Join),
    Buzz(Buzz),
    SubmitScore(SubmitScore),
    StartRound(StartRound),
    PlayerGuessed(PlayerGuessed),
    RequestReplay(RequestReplay),
    ShowAnswer(ShowAnswer),
    UpdateSettings(GameSettings),
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct PlayerJoined {
    pub username: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct PlayerUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scores: Option<Vec<(usize, f32)>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct UpdatePlayers(pub HashMap<String, PlayerUpdate>);

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct CorrectAnswer {
    pub name: String,
    pub artist: String,
    pub album_cover_url: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(tag = "state", content = "params", rename_all = "snake_case")]
pub enum GameStateParams {
    WaitingOnRoundStart {
        last_round_answer: Option<CorrectAnswer>,
    },
    Listening {
        time_remaining_ms: i64,
        total_duration_ms: i64,
    },
    Guessing {
        player: String,
        time_remaining_ms: i64,
        total_duration_ms: i64,
    },
    WaitingOnCorrectAnswer,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct GameStateUpdate {
    #[serde(flatten)]
    pub params: GameStateParams,
    pub round: usize,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientBoundPacket {
    UpdatePlayers(UpdatePlayers),
    UpdateGameState(GameStateUpdate),
    UpdateSettings(GameSettings),
}

impl ClientBoundPacket {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap()
    }
}
