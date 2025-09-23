use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
pub struct Join {
    pub username: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Buzz;

#[derive(Serialize, Deserialize, Debug)]
pub struct SubmitScore {
    pub round: i32,
    pub player: String,
    pub score: f32,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PlayerGuessed {
    pub player: String,
    pub round: i32,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct StartRound;

#[derive(Serialize, Deserialize, Debug)]
pub struct RequestReplay;

#[derive(Serialize, Deserialize, Debug)]
pub struct ShowAnswer;

#[derive(Serialize, Deserialize, Debug)]
// #[serde(tag = "type", rename_all = "snake_case")]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerBoundPacket {
    Join(Join),
    Buzz(Buzz),
    SubmitScore(SubmitScore),
    StartRound(StartRound),
    PlayerGuessed(PlayerGuessed),
    RequestReplay(RequestReplay),
    ShowAnswer(ShowAnswer),
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct PlayerJoined {
    pub username: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PlayerIsGuessing {
    pub username: String,
    /// Server timestamp when player started guessing in ms
    pub timestamp: i64,
    /// Total duration for player to guess in ms
    /// Player turn ends at timestamp + guess_duration server time
    pub guess_duration: i64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct UpdateScore {
    pub score: Vec<f32>,
    pub player: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct CorrectAnswer {
    pub name: String,
    pub artist: String,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
// #[serde(tag = "game_state", rename_all = "snake_case")]
// #[serde(rename_all = "snake_case")]
#[serde(tag = "state", content = "params", rename_all = "snake_case")]
pub enum GameStateUpdate {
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
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ClientBoundPacket {
    PlayerJoined(PlayerJoined),
    UpdateScore(UpdateScore),
    UpdateGameState(GameStateUpdate),
}

impl ClientBoundPacket {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap()
    }
}
