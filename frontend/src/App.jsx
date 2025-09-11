import { useEffect, useState } from "react";
import { createWebSocket } from "./websocket.js";
import PlayerList from "./components/PlayerList.jsx";
import Scoreboard from "./components/Scoreboard.jsx";
import Controls from "./components/Controls.jsx";
import Messages from "./components/Messages.jsx";
import TimerButton from "./components/TimerButton.jsx";
import BuzzButton from "./components/BuzzButton.jsx";

export default function App() {
  const [username, setUsername] = useState(null);
  const [players, setPlayers] = useState({});
  const [messages, setMessages] = useState([]);
  const [round, setRound] = useState(null);
  const [ws, setWs] = useState(null);
  const [guessingPlayer, setGuessingPlayer] = useState(null);

  const [gameState, setGameState] = useState("waiting_start");
  // possible values: "waiting_start" | "listening" | "guessing" | "waiting_answer" | "scoring"

  useEffect(() => {
    const socket = createWebSocket(handlePacket);
    setWs(socket);
    return () => socket.close();
  }, []);

  function handlePacket(pkt) {
    switch (pkt.type) {
      case "player_joined":
        setPlayers(prev => ({ ...prev, [pkt.username]: [] }));
        addMessage(`${pkt.username} joined`);
        break;
      case "player_buzzed":
        setGameState("guessing");
        addMessage(`${pkt.username} buzzed`);
        break;
      case "update_score":
        setPlayers(prev => ({ ...prev, [pkt.player]: pkt.score }));
        addMessage(`Scores updated for ${pkt.player}`);
        break;
      case "round_start":
        setGameState("listening");
        setRound(pkt.round);
        addMessage(`Round ${pkt.round} started`);
        break;
      case "round_end":
        setRound(null);
        addMessage(`Round ${pkt.round} ended: ${pkt.name} — ${pkt.artist}`);
        break;
      default:
        console.warn("Unknown packet", pkt);
    }
  }

  function addMessage(msg) {
    setMessages(prev => [msg, ...prev]);
  }

  function joinGame(formData) {
    if (!ws) return;
    const username = formData.get("username")
    ws.send(JSON.stringify({ type: "join", username }));
    setUsername(username);
  }

  function send(type, payload = {}) {
    if (!ws) return;
    ws.send(JSON.stringify({ type, ...payload }));
  }

  return (
    <div style={{ fontFamily: "system-ui", margin: "20px" }}>
      <Controls state="waiting_start" />
      <br />
        <Controls state="listening"/>
      <br/>
      <Controls state="guessing"/>
      <br />
      <Controls state="waiting_answer"/>
      <br />
      <TimerButton onClick={() => send("buzz")} ><p>lol </p></TimerButton>
      <TimerButton onClick={() => console.log("buzz")} />
      <h1>Guess the Song</h1>
      <BuzzButton
        duration={7000}
        autoStart={false}
        onBuzz={() => console.log("buzzed!")}
        onComplete={() => console.log("time up!")}
      />


      {username === null ? (
        <form action={joinGame}>
          <label htmlFor="email">Select username: </label>
          <input id="username" name="username" />
          <button>Join the game</button>
        </form>

      ) : <><div style={{ display: "flex", gap: "20px", alignItems: "flex-start" }}>
        <PlayerList players={players} />
        <Controls
          state={gameState}
          onBuzz={() => send("buzz")}
          onStart={() => send("start_round")}
          onEnd={() => send("end_round")}
          disabled={!username}
        />
      </div>

        <div style={{ marginTop: "12px" }}>
          <strong>Round:</strong> {round ?? "-"}
        </div>

        <Scoreboard players={players} />
        <Messages messages={messages} /></>}
    </div>
  );
}
