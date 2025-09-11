use std::collections::VecDeque;

use anyhow::Context;
use axum::extract::ws::WebSocket;

#[derive(Default)]
pub struct Round {
    pub name: String,
    pub artist: String,
}

#[derive(Default)]
pub struct Player {
    pub scores: Vec<f32>,
    pub username: String,
}

#[derive(Default)]
pub struct RoomState {
    pub rounds: Vec<Round>,
    pub players: Vec<Player>,
    buzz_queue: VecDeque<String>,
}

impl RoomState {
    pub fn new_round(&mut self) {
        let round = Round {
            name: "a".to_owned(),
            artist: "b".to_owned(),
        };
        self.rounds.push(round);
        for player in self.players.iter_mut() {
            player.scores.push(0.0);
        }
    }

    pub fn update_score(
        &mut self,
        username: &str,
        round: i32,
        score: f32,
    ) -> anyhow::Result<Vec<f32>> {
        let Some(player) = self.players.iter_mut().find(|p| p.username == username) else {
            anyhow::bail!("player {} is not found", username);
        };
        let Some(val) = player.scores.get_mut(round as usize) else {
            anyhow::bail!("round {} is invalid", round);
        };
        *val = score;
        Ok(player.scores.clone())
    }

    pub fn add_player(&mut self, username: String) {
        let scores = vec![0.0; self.rounds.len()];
        self.players.push(Player { scores, username });
    }

    pub fn handle_buzz(&mut self, player: &str) {
        if !self.buzz_queue.iter().any(|p| player == p.as_str()) {
            self.buzz_queue.push_back(player.into())
        }
    }

    // pub async fn handle_socket(&mut self, socket: WebSocket) {}
}
