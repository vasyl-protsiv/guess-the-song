"use client"

import { useState, useEffect, useRef } from "react"
import "./App.css"

function RadialProgressBar({ progress, children }) {
  const size = 180;
  const strokeThickness = 8;
  const radius = (size - strokeThickness) / 2;
  const circumference = 2 * Math.PI * radius;
  const dashoffset = circumference * (1 - progress);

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

function mergeScores(a, b) {
  const result = [];
  let i = 0, j = 0;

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
      value = { ...player, ...update, scores: mergeScores(player.scores, update.scores || []) };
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

function Settings() {
  const modalRef = useRef(null);

  return (
    <dialog ref={modalRef} className="modal">
      {children}
    </dialog>
  );
}


function SettingsDialog({ settings, onSubmit }) {
  const dialogRef = useRef(null);
  const [playlist, setPlaylist] = useState('');
  const [listeningDuration, setListeningDuration] = useState(0);
  const [guessingDuration, setGuessingDuration] = useState(0);

  useEffect(() => {
    setPlaylist(settings.playlist_url ?? '');
    setListeningDuration((settings.listening_duration_ms ?? 0) / 1000.0)
    setGuessingDuration((settings.guessing_duration_ms ?? 0) / 1000);
  }, [settings]);

  const open = () => dialogRef.current?.showModal();
  const close = () => dialogRef.current?.close();

  const handleSubmit = (e) => {
    e.preventDefault();
    onSubmit({ playlist_url: playlist, listening_duration_ms: listeningDuration * 1000, guessing_duration_ms: guessingDuration * 1000 });
  };

  return (
    <>
      <button id="openSettings" onClick={open}>
        Settings
      </button>

      <dialog ref={dialogRef} id="settings">
        <h2>Settings</h2>
        <form onSubmit={handleSubmit}>
          <label htmlFor="playlist">
            Spotify playlist URI
          </label>
          <input
            type="text"
            id="playlist"
            name="playlist"
            placeholder="spotify:playlist:37i9dQZF1DX1rVvRgjX59F"
            value={playlist}
            onChange={e => setPlaylist(e.target.value)}
            required
            style={{ width: '100%'}}
          />
          <label htmlFor="listening_duration">
            Listening duration (Seconds)
          </label>
          <input
            type="number"
            id="listening_duration"
            name="listening_duration"
            placeholder="10"
            value={listeningDuration}
            onChange={e => setListeningDuration(Number(e.target.value))}
            required
            style={{ width: '100%' }}
          />
          <label htmlFor="guessing_duration">
            Guessing duration (Seconds)
          </label>
          <input
            type="number"
            id="guessing_duration"
            name="guessing_duration"
            placeholder="10"
            value={guessingDuration}
            onChange={e => setGuessingDuration(Number(e.target.value))}
            required
            style={{ width: '100%' }}
          />
          <div style={{ marginTop: '1rem' }}>
            <button type="submit">Save</button>
            <button type="button" onClick={close} style={{ marginLeft: '0.5rem' }}>
              Cancel
            </button>
          </div>
        </form>
      </dialog>
    </>
  );
}


function App() {
  const [gameState, setGameState] = useState(null)
  const [username, setUsername] = useState("")
  const [isConnected, setIsConnected] = useState(false)
  const [players, setPlayers] = useState(new Map())
  const [inputUsername, setInputUsername] = useState("")
  const [startTime, setStartTime] = useState(null)
  const [showSettings, setShowSettings] = useState(false)
  const [settings, setSettings] = useState(false)
  const settingsRef = useRef(null);

  const wsRef = useRef(null)

  const sendSubmit = (score) => {
    sendMessage("submit_score", { score })
  }


  useEffect(() => {
    console.log("use effect ws")
    // if (username && !wsRef.current) {
    //   connectWebSocket()
    // }
    if (!username) {
      return;
    }
    console.log("have username")

    // const ws = new WebSocket("ws://" + location.host + "/ws")
    // const ws = new WebSocket("ws://127.0.0.1:3000/ws")
    const ws = new WebSocket("ws://192.168.0.254:3000/ws")
    wsRef.current = ws

    ws.onopen = () => {
      setIsConnected(true)

      ws.send(
        JSON.stringify({
          type: "join",
          data: { username },
        }),
      )
    }

    ws.onmessage = (event) => {
      const packet = JSON.parse(event.data)
      handleServerMessage(packet)
    }

    ws.onclose = () => {
      setIsConnected(false)
      wsRef.current = null
    }

    ws.onerror = (error) => {
      console.error("WebSocket error:", error)
    }

    return () => {
      console.log("cleanup")

      if (wsRef.current) {
        console.log("closing ws")

        wsRef.current.close()
        wsRef.current = null;
      }
    }
  }, [username])

  const requestRef = useRef(null);
  const [progress, setProgress] = useState(null);

  useEffect(() => {
    function step(timestamp) {
      if (startTime === null) {
        cancelAnimationFrame(requestRef.current);
        return;
      }
      const diff = timestamp - startTime;
      if (diff >= gameState.params.total_duration_ms) {
        setStartTime(null);
        setProgress(1.0);
        cancelAnimationFrame(requestRef.current);
        return;
      }
      setProgress((performance.now() - startTime) / gameState.params.total_duration_ms);
      requestRef.current = requestAnimationFrame(step);
    }

    requestRef.current = requestAnimationFrame(step);
    return () => cancelAnimationFrame(requestRef.current);
  }, [startTime]);

  const handleServerMessage = (packet) => {
    switch (packet.type) {
      case "update_players":
        setPlayers((prev) => handlePlayerUpdate(prev, new Map(Object.entries(packet.data))));
        break

      case "update_game_state":
        setGameState(packet.data)
        setStartTime(packet.data?.params?.total_duration_ms ? performance.now() - packet.data.params.total_duration_ms + packet.data.params.time_remaining_ms : null);
        break
      case "update_settings":
        setSettings(packet.data)
        break
    }
  }

  const sendMessage = (type, data = null) => {
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      wsRef.current.send(JSON.stringify({ type, data }))
    }
  }

  const handleJoin = (e) => {
    e.preventDefault()
    if (inputUsername.trim()) {
      setUsername(inputUsername.trim())
    }
  }

  const handleStartRound = () => {
    sendMessage("start_round")
  }

  const handleBuzz = () => {
    sendMessage("buzz")
  }

  const handlePlayerGuessed = () => {
    if (performance.now() - startTime > 1000) {
      sendMessage("player_guessed")
    }
  }

  const handleShowAnswer = () => {
    sendMessage("show_answer")
  }

  const handleRequestReplay = () => {
    sendMessage("request_replay")
  }

  const formatTime = (ms) => {
    return Math.ceil(ms / 1000)
  }

  if (!username) {
    return (
      <div className="app">
        <div className="join-container">
          <h1>Guess the Song</h1>
          <form onSubmit={handleJoin} className="join-form">
            <input
              type="text"
              placeholder="Enter your username"
              value={inputUsername}
              onChange={(e) => setInputUsername(e.target.value)}
              className="username-input"
              maxLength={20}
            />
            <button type="submit" className="join-button">
              Join Game
            </button>
          </form>
        </div>
      </div>
    )
  }

  if (!isConnected) {
    return (
      <div className="app">
        <div className="loading-container">
          <h2>Connecting to game...</h2>
          <div className="spinner"></div>
        </div>
      </div>
    )
  }

  return (
    <div className="app">
      <dialog ref={settingsRef} id="settings">
        <p>settings here</p>
        <button id="closeSettings" onClick={() => settingsRef.current?.close()} >Close</button>
      </dialog>
      <header className="game-header">
        <h1>Guess the Song</h1>
        <div className="player-info">
          <span>
            Playing as: <strong>{username}</strong>
          </span>
          <span className="connection-status">● Connected</span>
        </div>
        <SettingsDialog settings={settings} onSubmit={(settings) => sendMessage("update_settings", settings)} />
        {/* <button id="openSettings" onClick={() => settingsRef.current?.showModal() }>Settings</button>         */}
      </header>

      <div className="game-area">
        {!gameState && (
          <div className="waiting-state">
            <h2>Waiting for game state...</h2>
          </div>
        )}

        {gameState?.state === "waiting_on_round_start" && (
          <div className="game-state waiting-start">
            {
              gameState.params.last_round_answer && (
                <>
                  <h2>This was</h2>
                  <img
                    src={gameState.params.last_round_answer.album_cover_url}
                    alt="Album cover"
                    style={{ maxWidth: 'calc(100% - 10px)' }}
                  />
                  <div className="song-name">{gameState.params.last_round_answer.name}</div>
                  <div className="artist-name">{gameState.params.last_round_answer.artist}</div>
                  <ScoreSelector handleSubmitScore={sendSubmit} />
                </>)
            }
            {
              Array.from(players.entries()).map(
                ([player, { scores, online, confirmed }]) => {
                  const total = scores.reduce((sum, [, value]) => sum + value, 0);
                  let last = 0.0;
                  if (scores.length > 0 && scores[scores.length - 1][0] === gameState.params.round - 1) {
                    last = scores[scores.length - 1][1];
                  }
                  return (
                    <div key={player} className="player-score" style={{ color: online ? "hsl(205 10% 80%)" : "hsl(205 10% 45%)" }} >
                      {player}: {total}
                      {last !== 0 && (
                        <>{" "}
                          <span style={{ color: last > 0 ? "#4db34d" : "#ff5722" }}>
                            ({last > 0 ? `+${last}` : last})
                          </span>
                        </>
                      )}
                      {online ? confirmed ? "✔️" : "❌" : null}
                    </div>
                  );
                })
            }
            <h2>Ready to start a new round?</h2>
            <button onClick={handleStartRound} className="primary-button" style={{ filter: players.get(username).confirmed ? "brightness(70%)" : "brightness(100%)" }}>
              Start Round (
              {players.values().reduce((cnt, player) => cnt + (player.confirmed && player.online), 0)}
              /
              {players.values().reduce((cnt, player) => cnt + (player.online), 0)}
              )
            </button>
          </div>
        )}

        {gameState?.state === "listening" && (
          <div className="game-state listening">
            <h2>Listen to the song...</h2>
            <RadialProgressBar progress={progress}>
              <button className="inside-radial-progress-bar" onClick={handleBuzz} onTouchStart={handleBuzz}>Buzz</button>
            </RadialProgressBar>
            <span className="time-remaining">{formatTime(gameState.params.total_duration_ms + startTime - performance.now())}s to listen</span>
          </div>
        )}

        {gameState?.state === "guessing" && (
          <div className="game-state guessing">
            <h2>
              {gameState.params.player === username
                ? "Your turn to guess!"
                : `${gameState.params.player} is guessing...`}
            </h2>
            {
              gameState.params.player === username ?
                <RadialProgressBar progress={progress}>
                  <button onClick={handlePlayerGuessed} className="inside-radial-progress-bar" style={{ background: "hsla(56, 50%, 50%, 1.00)" }}>Done</button>
                </RadialProgressBar> :
                <RadialProgressBar progress={progress}>
                  <button onClick={handleBuzz} onTouchStart={handleBuzz} className="inside-radial-progress-bar" style={{ background: "hsla(9, 50%, 50%, 1.00)" }}>Buzz</button>
                </RadialProgressBar>
            }
            <span className="time-remaining">{formatTime(gameState.params.total_duration_ms + startTime - performance.now())}s to guess</span>
          </div>
        )}

        {gameState?.state === "waiting_on_correct_answer" && (
          <div className="game-state waiting-answer">
            <h2>All guesses are in!</h2>
            <div
              className="button-wrapper"
              style={{ height: 160, position: "relative" }}
            >
              <button onClick={handleBuzz} onTouchStart={handleBuzz} className="inside-radial-progress-bar">Buzz</button>
            </div>
            <div className="answer-actions">
              <button onClick={handleShowAnswer} className="primary-button" style={{ filter: players.get(username).confirmed ? "brightness(70%)" : "brightness(100%)" }}>
                Show Answer (
                {players.values().reduce((cnt, player) => cnt + (player.confirmed && player.online), 0)}
                /
                {players.values().reduce((cnt, player) => cnt + (player.online), 0)}
                )
              </button>
              <button onClick={handleRequestReplay} className="secondary-button">
                Replay Song
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  )
}

export default App

function ScoreSelector({ handleSubmitScore }) {
  const [score, setScore] = useState(0.0);

  const submitScore = (s) => {
    setScore(s);
    handleSubmitScore(s);
  }

  return <div>
    <label htmlFor="score" style={{ marginRight: "0.5rem" }}>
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
      style={{ width: "40px" }} />
    <div>
      <button className="score-button" type="button" style={{ color: "#ff5722" }} onClick={() => submitScore(-1)}>-1</button>
      <button className="score-button" type="button" style={{ color: "hsl(205 10% 80%)" }} onClick={() => submitScore(0)}>0</button>
      <button className="score-button" type="button" style={{ color: "#4db34d" }} onClick={() => submitScore(0.5)}>0.5</button>
      <button className="score-button" type="button" style={{ color: "#4db34d" }} onClick={() => submitScore(1)}>1</button>
    </div>
  </div>;
}
