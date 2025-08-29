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
pub struct StartRound;

#[derive(Serialize, Deserialize, Debug)]
pub struct EndRound;

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerBoundPacket {
    Join(Join),
    Buzz(Buzz),
    SubmitScore(SubmitScore),
    StartRound(StartRound),
    EndRound(EndRound),
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PlayerJoined {
    pub username: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct PlayerBuzzed {
    pub username: String,
    pub timestamp: i64,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct UpdateScore {
    pub score: Vec<f32>,
    pub player: String,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct RoundEnd {
    pub name: String,
    pub artist: String,
    pub round: i32,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct RoundStart {
    pub round: i32,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientBoundPacket {
    PlayerJoined(PlayerJoined),
    PlayerBuzzed(PlayerBuzzed),
    UpdateScore(UpdateScore),
    RoundStart(RoundStart),
    RoundEnd(RoundEnd),
}
