import { useState, useEffect, useRef } from "react";
import "./App.css";

function ScoreRow({ player }) {
  const { name, total, last, online, confirmed } = player;
  const formattedLast = last === 0 ? "—" : `${last > 0 ? "+" : ""}${last}`;
  const lastClass =
    last === 0 ? "last-zero" : last > 0 ? "last-up" : "last-down";
  const status = !online ? "⚠︎" : confirmed ? "✔" : "";

  return (
    <div className="score-row">
      <div className="col name">{name}</div>
      <div className="col total">{total}</div>
      <div className={`col last ${lastClass}`}>{formattedLast}</div>
      <div className="col ready">{status}</div>
    </div>
  );
}

function ScoreSelector({ handleSubmitScore }) {
  const [score, setScore] = useState(0.0);

  const submitScore = (s) => {
    setScore(s);
    handleSubmitScore(s);
  };

  return (
    <div className="score-selector">
      <label htmlFor="score" style={{ marginRight: "1ch" }}>
        Your score:
      </label>
      <input
        id="score"
        type="number"
        value={score}
        onChange={(e) => submitScore(Number(e.target.value))}
        step={0.5}
        min={-10}
        max={10}
      />
      <div>
        <button
          className="score-button"
          type="button"
          style={{ background: "hsl(15, 70%, 50%)" }}
          onClick={() => submitScore(-1)}
        >
          -1
        </button>
        <button
          className="score-button"
          type="button"
          style={{ background: "hsl(205 10% 60%)" }}
          onClick={() => submitScore(0)}
        >
          0
        </button>
        <button
          className="score-button"
          type="button"
          style={{ background: "hsl(120, 25%, 50%)" }}
          onClick={() => submitScore(0.5)}
        >
          0.5
        </button>
        <button
          className="score-button"
          type="button"
          style={{ background: "hsl(120, 40%, 50%)" }}
          onClick={() => submitScore(1)}
        >
          1
        </button>
      </div>
    </div>
  );
}

function RadialProgressBar({ startTime, totalDuration, children }) {
  const [progress, setProgress] = useState(
    (performance.now() - startTime) / totalDuration,
  );
  const requestRef = useRef(null);

  const size = 180;
  const strokeThickness = 8;
  const radius = (size - strokeThickness) / 2;
  const circumference = 2 * Math.PI * radius;
  const dashoffset = circumference * (1 - progress);

  useEffect(() => {
    function step(timestamp) {
      if (startTime === null) {
        cancelAnimationFrame(requestRef.current);
        return;
      }
      const diff = timestamp - startTime;
      if (diff >= totalDuration) {
        setProgress(1.0);
        cancelAnimationFrame(requestRef.current);
        return;
      }
      setProgress((performance.now() - startTime) / totalDuration);
      requestRef.current = requestAnimationFrame(step);
    }

    requestRef.current = requestAnimationFrame(step);
    return () => cancelAnimationFrame(requestRef.current);
  }, [startTime, totalDuration, progress]);

  return (
    <div
      className="timer-wrapper"
      style={{ height: size, position: "relative" }}
    >
      <svg
        className="progress-ring"
        width={size}
        height={size}
        viewBox={`0 0 ${size} ${size}`}
      >
        <defs>
          <linearGradient id="ringGradient" x1="0%" y1="0%" x2="100%" y2="0%">
            <stop offset="0%" stopColor="hsl(142, 19%, 58%)" />
            <stop offset="100%" stopColor="hsl(189, 25%, 43%)" />
          </linearGradient>
        </defs>

        <circle
          className="ring-progress"
          cx={size / 2}
          cy={size / 2}
          r={radius}
          stroke="url(#ringGradient)"
          strokeWidth={strokeThickness}
          strokeLinecap="round"
          fill="none"
          strokeDasharray={circumference}
          strokeDashoffset={dashoffset}
          style={{
            transform: "rotate(-90deg)",
            transformOrigin: "50% 50%",
          }}
        />
      </svg>

      {children}
    </div>
  );
}

function RemainingTime({ startTime, totalDuration }) {
  const [timeRemaining, setTimeRemaining] = useState(
    totalDuration + startTime - performance.now(),
  );

  const formatTime = (ms) => {
    return Math.max(0, ms / 1000).toFixed(1);
  };

  const requestRef = useRef(null);

  useEffect(() => {
    function step(timestamp) {
      if (startTime === null) {
        cancelAnimationFrame(requestRef.current);
        return;
      }
      const diff = timestamp - startTime;
      if (diff >= totalDuration) {
        setTimeRemaining(0.0);
        cancelAnimationFrame(requestRef.current);
        return;
      }

      setTimeRemaining(totalDuration + startTime - performance.now());
      requestRef.current = requestAnimationFrame(step);
    }

    requestRef.current = requestAnimationFrame(step);
    return () => cancelAnimationFrame(requestRef.current);
  }, [startTime, totalDuration]);

  return <span className="time-remaining">{formatTime(timeRemaining)}</span>;
}

function mergeScores(a, b) {
  const result = [];
  let i = 0,
    j = 0;

  while (i < a.length && j < b.length) {
    const roundA = a[i][0];
    const roundB = b[j][0];

    if (roundA < roundB) {
      result.push(a[i++]);
    } else if (roundA > roundB) {
      result.push(b[j++]);
    } else {
      if (b[j][1] !== 0) {
        result.push(b[j]);
      }
      i++;
      j++;
    }
  }
  while (i < a.length) {
    result.push(a[i++]);
  }
  while (j < b.length) {
    result.push(b[j++]);
  }
  return result;
}

function handlePlayerUpdate(players, updates) {
  const allPlayers = new Set([...players.keys(), ...updates.keys()]);
  const entries = [];
  for (const name of allPlayers) {
    const player = players.get(name);
    const update = updates.get(name);
    let value = null;
    if (player === undefined) {
      value = update;
    } else if (update === undefined) {
      value = player;
    } else {
      value = {
        ...player,
        ...update,
        scores: mergeScores(player.scores, update.scores || []),
      };
    }
    const total = value.scores.reduce((s, [, v]) => s + v, 0);
    entries.push({ name, value, total });
  }
  entries.sort((x, y) => y.total - x.total);

  const result = new Map();
  for (const { name, value } of entries) {
    result.set(name, value);
  }

  return result;
}

function SettingsDialog({ settings, onSubmit }) {
  const dialogRef = useRef(null);
  const [playlist, setPlaylist] = useState("");
  const [listeningDuration, setListeningDuration] = useState("");
  const [guessingDuration, setGuessingDuration] = useState("");
  const [speed, setSpeed] = useState("");
  const [reverse, setReverse] = useState(false);

  useEffect(() => {
    setPlaylist(settings.playlist_url);
    setListeningDuration(settings.listening_duration_ms / 1000);
    setGuessingDuration(settings.guessing_duration_ms / 1000);
    setSpeed(settings.speed);
    setReverse(settings.reverse);
  }, [settings]);

  const open = () => dialogRef.current?.showModal();
  const close = () => dialogRef.current?.close();

  const handleSubmit = (e) => {
    e.preventDefault();
    onSubmit({
      playlist_url: playlist,
      listening_duration_ms: listeningDuration * 1000,
      guessing_duration_ms: guessingDuration * 1000,
      speed,
      reverse,
    });
  };

  const parseNumber = (s) => (s === "" ? "" : Number(s));

  return (
    <>
      <div id="openSettings" onClick={open}>
        ⚙️
      </div>

      <dialog ref={dialogRef} id="settings">
        <div className="settings-title">Settings</div>

        <form onSubmit={handleSubmit}>
          <label htmlFor="playlist">Spotify playlist URI</label>
          <input
            type="text"
            id="playlist"
            name="playlist"
            placeholder="spotify:playlist:37i9dQZF1DX1rVvRgjX59F"
            value={playlist}
            onChange={(e) => setPlaylist(e.target.value)}
            required
          />
          <label htmlFor="listening_duration">
            Listening duration (seconds)
          </label>
          <input
            type="number"
            id="listening_duration"
            name="listening_duration"
            placeholder="10"
            value={listeningDuration}
            onChange={(e) => setListeningDuration(parseNumber(e.target.value))}
            required
          />
          <label htmlFor="guessing_duration">Guessing duration (seconds)</label>
          <input
            type="number"
            id="guessing_duration"
            name="guessing_duration"
            placeholder="10"
            value={guessingDuration}
            onChange={(e) => setGuessingDuration(parseNumber(e.target.value))}
            required
          />
          <label htmlFor="speed">Playback speed</label>
          <input
            type="number"
            id="speed"
            name="speed"
            placeholder="1"
            min={0.2}
            max={10}
            step={0.1}
            value={speed}
            onChange={(e) => setSpeed(parseNumber(e.target.value))}
            required
          />
          <input
            type="checkbox"
            id="reverse"
            name="reverse"
            checked={reverse}
            onChange={(e) => setReverse(e.target.checked)}
            style={{ width: 15, marginRight: 3 }}
          />
          <label htmlFor="reverse">Playback reversed</label>
          <div style={{ marginTop: "1rem" }}>
            <button type="submit">Save</button>
            <button
              type="button"
              onClick={close}
              style={{ marginLeft: "0.5rem" }}
            >
              Cancel
            </button>
          </div>
        </form>
      </dialog>
    </>
  );
}

function Game({ username, onLogout }) {
  const [gameState, setGameState] = useState(null);
  const [players, setPlayers] = useState(new Map());
  const [startTime, setStartTime] = useState(null);
  const [settings, setSettings] = useState(null);

  const wsRef = useRef(null);

  useEffect(() => {
    const ws = new WebSocket("ws://" + location.host + "/ws");
    wsRef.current = ws;

    ws.onopen = () => {
      sendMessage("join", { username });
    };

    ws.onmessage = (event) => {
      const packet = JSON.parse(event.data);
      handleServerMessage(packet);
    };

    ws.onclose = () => {
      wsRef.current = null;
    };

    ws.onerror = (error) => {
      console.error("WebSocket error:", error);
    };

    return () => {
      if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
        console.log("close", wsRef.current.readyState);
        wsRef.current.close();
        wsRef.current = null;
      }
    };
  }, [username]);

  const handleServerMessage = (packet) => {
    switch (packet.type) {
      case "update_players":
        setPlayers((prev) =>
          handlePlayerUpdate(prev, new Map(Object.entries(packet.data))),
        );
        break;

      case "update_game_state":
        console.log(packet.data);
        setGameState(packet.data);
        setStartTime(
          packet.data?.params?.total_duration_ms
            ? performance.now() -
                packet.data.params.total_duration_ms +
                packet.data.params.time_remaining_ms
            : null,
        );
        break;
      case "update_settings":
        setSettings(packet.data);
        break;
    }
  };

  const sendMessage = (type, data = null) => {
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      wsRef.current.send(JSON.stringify({ type, data }));
    }
  };

  const handleBuzz = () => {
    sendMessage("buzz");
  };

  const handlePlayerGuessed = () => {
    if (performance.now() - startTime > 500) {
      sendMessage("player_guessed");
    }
  };

  if (players.size === 0 || gameState === null || settings === null) {
    return (
      <div className="app">
        <div className="loading-container">
          <h2>Connecting to game...</h2>
          <div className="spinner"></div>
        </div>
      </div>
    );
  }

  return (
    <div className="app">
      <header className="game-header">
        <h1>Guess the Song</h1>
        <div className="player-info">
          <div onClick={onLogout}>{username}</div>
          {gameState.state == "waiting_on_round_start" && (
            <SettingsDialog
              settings={settings}
              onSubmit={(settings) => sendMessage("update_settings", settings)}
            />
          )}
        </div>
      </header>

      <div className="game-area">
        {gameState.state === "waiting_on_round_start" && (
          <div className="game-state waiting-start">
            {gameState.params.last_round_answer && (
              <>
                <h2>This was</h2>
                <img
                  src={gameState.params.last_round_answer.album_cover_url}
                  alt="Album cover"
                  style={{ maxWidth: "100%", alignSelf: "center" }}
                />
                <div className="song-name">
                  {gameState.params.last_round_answer.name}
                </div>
                <div className="artist-name">
                  {gameState.params.last_round_answer.artist}
                </div>
                <hr />
                <ScoreSelector
                  handleSubmitScore={(score) =>
                    sendMessage("submit_score", { score })
                  }
                />
              </>
            )}
            <div className="scoreboard">
              <div className="scoreboard-header">
                <div className="col name">Player</div>
                <div className="col total">Total</div>
                <div className="col last">Last</div>
                <div className="col ready">Ready</div>
              </div>

              <div className="scoreboard-body">
                {Array.from(players.entries()).map(
                  ([name, { scores, online, confirmed }]) => {
                    const total = scores.reduce(
                      (sum, [, value]) => sum + value,
                      0,
                    );
                    let last = 0.0;
                    if (
                      scores.length > 0 &&
                      scores[scores.length - 1][0] === gameState.round - 1
                    ) {
                      last = scores[scores.length - 1][1];
                    }
                    return (
                      <ScoreRow
                        key={name}
                        player={{ name, total, last, online, confirmed }}
                      />
                    );
                  },
                )}
              </div>
            </div>
            <hr />
            <h2>Ready to start round {gameState.round + 1}?</h2>
            <button
              onClick={() => sendMessage("start_round")}
              className="primary-button"
              style={{
                filter: players.get(username).confirmed
                  ? "brightness(70%)"
                  : "brightness(100%)",
              }}
            >
              Start Round (
              {players
                .values()
                .reduce(
                  (cnt, player) => cnt + (player.confirmed && player.online),
                  0,
                )}
              /
              {players.values().reduce((cnt, player) => cnt + player.online, 0)}
              )
            </button>
          </div>
        )}

        {gameState.state === "listening" && (
          <div className="game-state listening">
            <h1>Round {gameState.round}</h1>
            <h2>Listen to the song</h2>
            <RadialProgressBar
              startTime={startTime}
              totalDuration={gameState.params.total_duration_ms}
            >
              <button
                className="inside-radial-progress-bar"
                onClick={handleBuzz}
                onTouchStart={handleBuzz}
              >
                Buzz
              </button>
            </RadialProgressBar>
            <RemainingTime
              startTime={startTime}
              totalDuration={gameState.params.total_duration_ms}
            />
          </div>
        )}

        {gameState.state === "guessing" && (
          <div className="game-state guessing">
            <h1>Round {gameState.round}</h1>
            <h2>
              {gameState.params.player === username
                ? "You are guessing"
                : `${gameState.params.player} is guessing`}
            </h2>
            {gameState.params.player === username ? (
              <RadialProgressBar
                startTime={startTime}
                totalDuration={gameState.params.total_duration_ms}
              >
                <button
                  onClick={handlePlayerGuessed}
                  className="inside-radial-progress-bar"
                  style={{ background: "hsla(56, 50%, 50%, 1.00)" }}
                >
                  Done
                </button>
              </RadialProgressBar>
            ) : (
              <RadialProgressBar
                startTime={startTime}
                totalDuration={gameState.params.total_duration_ms}
              >
                <button
                  onClick={handleBuzz}
                  onTouchStart={handleBuzz}
                  className="inside-radial-progress-bar"
                  style={{ background: "hsla(9, 50%, 50%, 1.00)" }}
                >
                  Buzz
                </button>
              </RadialProgressBar>
            )}
            <RemainingTime
              startTime={startTime}
              totalDuration={gameState.params.total_duration_ms}
            />
            <div className="buzz-time">
              Buzzed after {gameState.params.time_to_buzz_ms / 1000}s
            </div>
          </div>
        )}

        {gameState.state === "waiting_on_correct_answer" && (
          <div className="game-state waiting-answer">
            <h1>Round {gameState.round}</h1>
            <h2>Any ideas?</h2>
            <div
              className="button-wrapper"
              style={{ height: 180, position: "relative" }}
            >
              <button
                onClick={handleBuzz}
                onTouchStart={handleBuzz}
                className="inside-radial-progress-bar"
              >
                Buzz
              </button>
            </div>
            <button
              onClick={() => sendMessage("show_answer")}
              className="primary-button"
              style={{
                filter: players.get(username).confirmed
                  ? "brightness(70%)"
                  : "brightness(100%)",
              }}
            >
              Show Answer (
              {players
                .values()
                .reduce(
                  (cnt, player) => cnt + (player.confirmed && player.online),
                  0,
                )}
              /
              {players.values().reduce((cnt, player) => cnt + player.online, 0)}
              )
            </button>
            <button
              onClick={() => sendMessage("request_replay")}
              className="secondary-button"
            >
              Replay Song
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

function App() {
  const [username, setUsername] = useState(null);

  const handleJoin = (formData) => {
    console.log(formData);
    const username = formData.get("username").trim();
    if (username) {
      setUsername(username);
    }
  };

  if (!username) {
    return (
      <div className="app">
        <div className="join-container">
          <h1>Guess the Song</h1>
          <form action={handleJoin} className="join-form">
            <input
              name="username"
              type="text"
              placeholder="Enter your username"
              className="username-input"
              maxLength={20}
            />
            <button type="submit" className="join-button">
              Join Game
            </button>
          </form>
        </div>
      </div>
    );
  }

  return <Game username={username} onLogout={() => setUsername(null)} />;
}

export default App;
