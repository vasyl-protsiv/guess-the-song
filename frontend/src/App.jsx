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

// function mergeScoreBoards(objA, objB) {
//   const result = {};
//   const players = new Set([...Object.keys(objA), ...Object.keys(objB)]);
//   for (const name of players) {
//     const a = objA[name] || [];
//     const b = objB[name] || [];
//     result[name] = mergeScoreBoard(a, b);
//   }

//   return result;
// }


function mergeScoreBoards(boardA, boardB) {
  const allPlayers = new Set([...boardA.keys(), ...boardB.keys()]);
  const entries = [];
  for (const name of allPlayers) {
    const a = boardA.get(name) || [];
    const b = boardB.get(name) || [];
    const mergedScores = mergeScores(a, b);
    const total = mergedScores.reduce((s, [, v]) => s + v, 0);
    entries.push({ name, scores: mergedScores, total });
  }

  entries.sort((x, y) => y.total - x.total);

  const result = new Map();
  for (const { name, scores } of entries) {
    result.set(name, scores);
  }
  return result;
}

function App() {
  const [gameState, setGameState] = useState(null)
  const [username, setUsername] = useState("")
  const [isConnected, setIsConnected] = useState(false)
  const [players, setPlayers] = useState([])
  const [scores, setScores] = useState({})
  const [scoreBoard, setScoreBoard] = useState(new Map())
  const [inputUsername, setInputUsername] = useState("")
  const [startTime, setStartTime] = useState(null)

  const sendSubmit = (score) => {
    // setScore(score);
    sendMessage("submit_score", {
      player: username,
      round: 1,
      score
    })
  }

  // const handleChange = (e) => {
  //   submitScore(Number(e.target.value))
  // }

  const wsRef = useRef(null)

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
      // Send join message
      ws.send(
        JSON.stringify({
          type: "join",
          data: { username },
        }),
      )
    }

    ws.onmessage = (event) => {
      console.log("on message", event.data)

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

    // connectWebSocket(ws)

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

  // const connectWebSocket = (ws) => {

  //   ws.onopen = () => {
  //     setIsConnected(true)
  //     // Send join message
  //     ws.send(
  //       JSON.stringify({
  //         type: "join",
  //         data: { username },
  //       }),
  //     )
  //   }

  //   ws.onmessage = (event) => {
  //     const packet = JSON.parse(event.data)
  //     handleServerMessage(packet)
  //   }

  //   ws.onclose = () => {
  //     setIsConnected(false)
  //     wsRef.current = null
  //   }

  //   ws.onerror = (error) => {
  //     console.error("WebSocket error:", error)
  //   }
  // }

  const handleServerMessage = (packet) => {
    switch (packet.type) {
      case "player_joined":
        setPlayers((prev) => [...prev.filter((p) => p !== packet.data.username), packet.data.username])
        break
      case "update_score":
        setScores((prev) => ({
          ...prev,
          [packet.data.player]: packet.data.score,
        }))
        break
      case "update_score_board":
        setScoreBoard((prev) => mergeScoreBoards(prev, new Map(Object.entries(packet.data))));
        break

      case "update_game_state":
        console.log("now game state is ", packet.data);
        // console.log("here", gameState?.state, gameState?.state == "waiting_on_round_start", packet.data.state, packet.data.state == "listening")
        setGameState(packet.data)
        if (packet.data.State) {
          setGameState(packet.data)
        }
        // setGameState(prevState => {
        //   if (prevState?.state === "waiting_on_round_start" && packet.data.state === "listening") {
        //     // const round = packet.data.params.round;
        //     console.log("new round started", packet.data, packet.data.params.round);
        //     setScores(prev => {
        //       return Object.fromEntries(
        //         Object.entries(prev).map(([player, arr]) => {
        //           const newArr = [...arr];
        //           newArr[packet.data.params.round - 1] = 0.0;
        //           return [player, newArr];
        //         })
        //       );
        //     });
        //   }
        //   return packet.data
        // })
        setStartTime(packet.data?.params ? performance.now() - packet.data.params.total_duration_ms + packet.data.params.time_remaining_ms : null);
        // if (gameState?.state == "waiting_on_round_start" && packet.data.state == "listening")
        // {
        //   console.log("new round started");
        //   setScores(prev => {
        //     return Object.fromEntries(
        //       Object.entries(prev).map(([player, arr]) => [player, [...arr, 0.0]])
        //     );
        //   });
        // }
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
    sendMessage("player_guessed")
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

  const getNonZeroScores = () => {
    const result = [];
    for (const player of Object.keys(scores)) {
      const playerScores = scores[player];
      if (playerScores.length === 0) continue;
      const lastScore = playerScores[playerScores.length - 1];
      if (lastScore === 0) continue;
      result.push([player, lastScore]);
    }
    return result.sort((a, b) => b[1] - a[1]);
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

              {/* {window.innerWidth + ' × ' + window.innerHeight + ' DPR:' + window.devicePixelRatio}
              Join Game {screen.width + ' × ' + screen.height + ' DPR:' + window.devicePixelRatio} */}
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
      <header className="game-header">
        <h1>Guess the Song</h1>
        <div className="player-info">
          <span>
            Playing as: <strong>{username}</strong>
          </span>
          <span className="connection-status">● Connected</span>
        </div>
      </header>
      <h1>{JSON.stringify(Array.from(scoreBoard.entries()))}</h1>
      {/* <div className="players-section">
        <h3>Players ({players.length})</h3>
        <div className="players-list">
          {players.map((player) => (
            <div key={player} className="player-item">
              <span className="player-name">{player}</span>
              <span className="player-score">Score: {scores[player]?.reduce((a, b) => a + b, 0) || 0}</span>
            </div>
          ))}
        </div>
      </div> */}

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
                  <h1>{gameState.params.last_round_answer.name}</h1>
                  <h2>{gameState.params.last_round_answer.artist}</h2>

                  <ScoreSelector handleSubmitScore={sendSubmit} />
                  {
                    Array.from(scoreBoard.entries()).map(
                      ([player, scores]) => {
                        const total = scores.reduce((sum, [, value]) => sum + value, 0);
                        let last = 0.0;
                        if (scores.length > 0 && scores[scores.length - 1][0] === gameState.params.round - 1) {
                          last = scores[scores.length - 1][1];
                        }
                        return (
                          <div key={player} className="player-score">
                            {player}: {total}
                            {last !== 0 && (
                              <>{" "}
                                <span style={{ color: last > 0 ? "#4db34d" : "#ff5722" }}>
                                  ({last > 0 ? `+${last}` : last})
                                </span>
                              </>
                            )}
                          </div>
                        );
                      })
                  }
                </>)
            }
            <h2>Ready to start a new round?</h2>
            <button onClick={handleStartRound} className="primary-button">
              Start Round
            </button>
          </div>
        )}

        {gameState?.state === "listening" && (
          <div className="game-state listening">
            <h2>Listen to the song...</h2>
            {/* <RadialProgressBar duration={gameState.params.total_duration_ms} timeRemaining={gameState.params.time_remaining_ms}> */}
            <RadialProgressBar progress={progress}>
              <button className="inside-radial-progress-bar" onClick={handleBuzz}>Buzz</button>
            </RadialProgressBar>
            <span className="time-remaining">{formatTime(gameState.params.total_duration_ms + startTime - performance.now())}s to listen</span>
            {/* <ProgressBar
              duration={gameState.params.total_duration_ms}
              isRunning={true}
              currentTime={gameState.params.time_remaining_ms}
              onComplete={() => console.log("Finished!")} /
            > */}
            {/* <div className="progress-container">
              <div className="progress-bar">
                <div
                  className="progress-fill"
                  style={{
                    width: `${calculateProgress(
                      gameState.params.time_remaining_ms,
                      gameState.params.total_duration_ms,
                    )}%`,
                  }}
                ></div>
              </div>
            </div> */}
            {/* <span className="time-remaining">{formatTime(gameState.params.time_remaining_ms)}s remaining</span> */}
            {/* <button onClick={handleBuzz} className="buzz-button">
              BUZZ!
            </button> */}
          </div>
        )}

        {gameState?.state === "guessing" && (
          // create vaiable here
          <div className="game-state guessing">
            <h2>
              {gameState.params.player === username
                ? "Your turn to guess!"
                : `${gameState.params.player} is guessing...`}
            </h2>
            {
              gameState.params.player === username ?
                // <RadialProgressBar duration={gameState.params.total_duration_ms} timeRemaining={gameState.params.time_remaining_ms}>
                <RadialProgressBar progress={progress}>
                  <button onClick={handlePlayerGuessed} className="inside-radial-progress-bar" style={{ background: "hsla(56, 50%, 50%, 1.00)" }}>Done</button>
                </RadialProgressBar> :
                // <RadialProgressBar duration={gameState.params.total_duration_ms} timeRemaining={gameState.params.time_remaining_ms}>
                <RadialProgressBar progress={progress}>
                  <button onClick={handleBuzz} className="inside-radial-progress-bar" style={{ background: "hsla(9, 50%, 50%, 1.00)" }}>Buzz</button>
                </RadialProgressBar>
            }
            {/* <ProgressBar
              duration={gameState.params.total_duration_ms}
              isRunning={true}
              currentTime={gameState.params.time_remaining_ms}
              onComplete={() => console.log("Finished!")} /
            > */}
            {/* <div className="progress-container">
              <div className="progress-bar guess-timer">
                <div
                  className="progress-fill"
                  style={{
                    width: `${calculateProgress(
                      gameState.params.time_remaining_ms,
                      gameState.params.total_duration_ms,
                    )}%`,
                  }}
                ></div>
              </div>
            </div> */}
            <span className="time-remaining">{formatTime(gameState.params.total_duration_ms + startTime - performance.now())}s to guess</span>
            {/* <div className="guess-actions">
              {gameState.params.player === username ? (
                <button onClick={handlePlayerGuessed} className="primary-button">
                  Done Guessing
                </button>
              ) :
                <button onClick={handleBuzz} className="buzz-button secondary">
                  Buzz (Queue for next guess)
                </button>
              }
            </div> */}
          </div>
        )}

        {gameState?.state === "waiting_on_correct_answer" && (
          <div className="game-state waiting-answer">
            <h2>All guesses are in!</h2>
            {/* <p>Ready to see the correct answer?</p> */}

            <div
              className="button-wrapper"
              style={{ height: 160, position: "relative" }}
            >
              <button onClick={handleBuzz} className="inside-radial-progress-bar">Buzz</button>
            </div>
            <div className="answer-actions">
              {/* <RadialProgressBar duration={10000} timeRemaining={10000}>
              <button onClick={handlePlayerGuessed} className="inside-radial-progress-bar">Done</button>
            </RadialProgressBar>
            <RadialProgressBar duration={7000} timeRemaining={5000}>
              <button onClick={() => setPlayers((p) => [...p, "lol"])} className="inside-radial-progress-bar" style={{background: "hsla(116, 71%, 52%, 1.00)"}}>More bars</button>
            </RadialProgressBar> */}
              <button onClick={handleShowAnswer} className="primary-button">
                Show Answer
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

