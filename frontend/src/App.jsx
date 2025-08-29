import { useEffect, useState } from "react";
import { createWebSocket } from "./websocket.js";
import PlayerList from "./components/PlayerList.jsx";
import Scoreboard from "./components/Scoreboard.jsx";
import Controls from "./components/Controls.jsx";
import Messages from "./components/Messages.jsx";

export default function App() {
  const [username, setUsername] = useState("");
  const [myUsername, setMyUsername] = useState(null);
  const [players, setPlayers] = useState({});
  const [messages, setMessages] = useState([]);
  const [round, setRound] = useState(null);
  const [ws, setWs] = useState(null);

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
        addMessage(`${pkt.username} buzzed`);
        break;
      case "update_score":
        setPlayers(prev => ({ ...prev, [pkt.player]: pkt.score }));
        addMessage(`Scores updated for ${pkt.player}`);
        break;
      case "round_start":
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

  function joinGame() {
    if (!ws) return;
    ws.send(JSON.stringify({ type: "join", username }));
    setMyUsername(username);
  }

  function send(type, payload = {}) {
    if (!ws) return;
    ws.send(JSON.stringify({ type, ...payload }));
  }

  return (
    <div style={{fontFamily: "system-ui", margin: "20px"}}>
      <h1>Guess the Song</h1>

      {!myUsername && (
        <div>
          <input
            placeholder="Enter username"
            value={username}
            onChange={e => setUsername(e.target.value)}
          />
          <button onClick={joinGame}>Join</button>
        </div>
      )}

      <div style={{display: "flex", gap: "20px", alignItems: "flex-start"}}>
        <PlayerList players={players} />
        <Controls
          onBuzz={() => send("buzz")}
          onStart={() => send("start_round")}
          onEnd={() => send("end_round")}
          disabled={!myUsername}
        />
      </div>

      <div style={{marginTop: "12px"}}>
        <strong>Round:</strong> {round ?? "-"}
      </div>

      <Scoreboard players={players} />
      <Messages messages={messages} />
    </div>
  );
}
