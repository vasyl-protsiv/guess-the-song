import { useState, useEffect, useRef } from "react";
import type { FormEvent, ReactNode } from "react";
import "./App.css";
import playIcon from "../../media/play.svg";
import pauseIcon from "../../media/pause.svg";

export interface Join {
  username: string;
}
export interface SubmitScore {
  score: number;
}
export interface GameSettings {
  playlist_url: string;
  listening_duration: number;
  guessing_duration: number;
  speed: number;
  reverse: boolean;
}

type PlaybackCommand = "play" | "pause" | { seek: number };

export type ServerBoundPacket =
  | { type: "join"; data: Join }
  | { type: "buzz" }
  | { type: "submit_score"; data: SubmitScore }
  | { type: "start_round" }
  | { type: "player_guessed" }
  | { type: "request_replay" }
  | { type: "show_answer" }
  | { type: "update_settings"; data: GameSettings }
  | { type: "playback_command"; data: PlaybackCommand };

export interface PlayerUpdate {
  scores?: Array<[number, number]>;
  online?: boolean;
  confirmed?: boolean;
}
export interface UpdatePlayers {
  [username: string]: PlayerUpdate;
}
export interface CorrectAnswer {
  name: string;
  artist: string;
  album_cover_url?: string;
  segment_start: number;
  segment_duration: number;
  track_duration: number;
}

export type GameStateParams =
  | {
      state: "waiting_on_round_start";
      params: { last_round_answer?: CorrectAnswer };
    }
  | {
      state: "listening";
      params: { time_remaining: number; total_duration: number };
    }
  | {
      state: "guessing";
      params: {
        player: string;
        time_remaining: number;
        total_duration: number;
        time_to_buzz: number;
      };
    }
  | { state: "waiting_on_correct_answer" };

export type GameStateUpdate = GameStateParams & {
  round: number;
};

export type PlaybackState =
  | { state: "playing"; position: number }
  | { state: "paused"; position: number };

export type ClientBoundPacket =
  | { type: "update_players"; data: UpdatePlayers }
  | { type: "update_game_state"; data: GameStateUpdate }
  | { type: "update_settings"; data: GameSettings }
  | { type: "playback_state"; data: PlaybackState };

export interface PlayerScore {
  name: string;
  total: number;
  last: number;
  state: "online" | "offline" | "confirmed";
}

export interface PlayerState {
  scores: Array<[number, number]>;
  online: boolean;
  confirmed: boolean;
}

function ScoreRow({ player }: { player: PlayerScore }) {
  const { name, total, last, state } = player;
  const formattedLast = last === 0 ? "—" : `${last > 0 ? "+" : ""}${last}`;
  const lastClass =
    last === 0 ? "last-zero" : last > 0 ? "last-up" : "last-down";
  const status = state === "offline" ? "⚠︎" : state === "confirmed" ? "✔" : "";

  return (
    <div className="score-row">
      <div className="col name">{name}</div>
      <div className="col total">{total}</div>
      <div className={`col last ${lastClass}`}>{formattedLast}</div>
      <div className="col ready">{status}</div>
    </div>
  );
}

function ScoreSelector({
  handleSubmitScore,
}: {
  handleSubmitScore: (s: number) => void;
}) {
  const [score, setScore] = useState(0.0);

  const submitScore = (s: number) => {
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

function RadialProgressBar({
  startTime,
  totalDuration,
  children,
}: {
  startTime: number;
  totalDuration: number;
  children: ReactNode;
}) {
  const [progress, setProgress] = useState(
    (performance.now() / 1000 - startTime) / totalDuration,
  );
  const requestRef = useRef<number>(null);

  const size = 180;
  const strokeThickness = 8;
  const radius = (size - strokeThickness) / 2;
  const circumference = 2 * Math.PI * radius;
  const dashoffset = circumference * (1 - progress);

  useEffect(() => {
    function step(timestamp: number) {
      const diff = timestamp / 1000 - startTime;
      if (diff >= totalDuration) {
        setProgress(1.0);
        return;
      }
      setProgress((timestamp / 1000 - startTime) / totalDuration);
      requestRef.current = requestAnimationFrame(step);
    }

    requestRef.current = requestAnimationFrame(step);

    return () => {
      if (requestRef.current) {
        cancelAnimationFrame(requestRef.current);
      }
    };
  }, [startTime, totalDuration]);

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

function RemainingTime({
  startTime,
  totalDuration,
}: {
  startTime: number;
  totalDuration: number;
}) {
  const [timeRemaining, setTimeRemaining] = useState(
    totalDuration + startTime - performance.now() / 1000,
  );

  const formatTime = (secs: number) => {
    return Math.max(0, secs).toFixed(1);
  };

  const requestRef = useRef<number>(null);

  useEffect(() => {
    function step(timestamp: number) {
      const diff = timestamp / 1000 - startTime;
      if (diff >= totalDuration) {
        setTimeRemaining(0.0);
        return;
      }

      setTimeRemaining(totalDuration + startTime - timestamp / 1000);
      requestRef.current = requestAnimationFrame(step);
    }
    requestRef.current = requestAnimationFrame(step);
    return () => {
      if (requestRef.current) {
        cancelAnimationFrame(requestRef.current);
      }
    };
  }, [startTime, totalDuration]);

  return <span className="time-remaining">{formatTime(timeRemaining)}</span>;
}

function mergeScores(
  a: Array<[number, number]>,
  b: Array<[number, number]>,
): Array<[number, number]> {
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

function handlePlayerUpdate(
  players: Map<string, PlayerState>,
  updates: Map<string, PlayerUpdate>,
) {
  const allPlayers = new Set([...players.keys(), ...updates.keys()]);
  const entries = [];
  for (const name of allPlayers) {
    const player = players.get(name);
    const update = updates.get(name);
    let value = null;
    if (player === undefined) {
      value = update as PlayerState;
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

function getConfirmationCount(players: Map<string, PlayerState>) {
  let confirmed = 0;
  let total = 0;
  for (const player of players.values()) {
    if (player.online) {
      total++;
      if (player.confirmed) {
        confirmed++;
      }
    }
  }
  return `(${confirmed}/${total})`;
}

function SettingsDialog({
  settings,
  onSubmit,
}: {
  settings: GameSettings;
  onSubmit: (settings: GameSettings) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [playlist, setPlaylist] = useState<string>("");
  const [listeningDuration, setListeningDuration] = useState<number>();
  const [guessingDuration, setGuessingDuration] = useState<number>();
  const [speed, setSpeed] = useState<number>();
  const [reverse, setReverse] = useState(false);

  useEffect(() => {
    setPlaylist(settings.playlist_url);
    setListeningDuration(settings.listening_duration);
    setGuessingDuration(settings.guessing_duration);
    setSpeed(settings.speed);
    setReverse(settings.reverse);
  }, [settings]);

  const open = () => dialogRef.current?.showModal();
  const close = () => dialogRef.current?.close();

  const handleSubmit = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    onSubmit({
      playlist_url: playlist,
      listening_duration: listeningDuration!,
      guessing_duration: guessingDuration!,
      speed: speed!,
      reverse,
    });
  };

  const parseNumber = (s: string) => (s === "" ? undefined : Number(s));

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
            value={listeningDuration ?? ""}
            onChange={(e) => setListeningDuration(parseNumber(e.target.value))}
            required
          />
          <label htmlFor="guessing_duration">Guessing duration (seconds)</label>
          <input
            type="number"
            id="guessing_duration"
            name="guessing_duration"
            placeholder="10"
            value={guessingDuration ?? ""}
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
            value={speed ?? ""}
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

interface AudioPlayerProps {
  currentTime: number;
  duration: number;
  isPlaying: boolean;
  sendCommand: (state: PlaybackCommand) => void;
  highlightStart?: number;
  highlightEnd?: number;
}

export function AudioPlayer({
  currentTime,
  duration,
  isPlaying,
  sendCommand,
  highlightStart,
  highlightEnd,
}: AudioPlayerProps) {
  const [hoverTime, setHoverTime] = useState<number | null>(null);

  const [progressPercent, setProgressPercent] = useState(
    ((performance.now() / 1000 - currentTime) / duration) * 100,
  );
  // const progressPercent = (currentTime / duration) * 100;
  const highlightStartPercent =
    highlightStart !== undefined ? (highlightStart / duration) * 100 : 0;
  const highlightEndPercent =
    highlightEnd !== undefined ? (highlightEnd / duration) * 100 : 0;

  const formatTime = (seconds: number) => {
    const mins = Math.floor(seconds / 60);
    const secs = Math.floor(seconds % 60);
    return `${mins}:${secs.toString().padStart(2, "0")}`;
  };

  const handleProgressClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const percent = (e.clientX - rect.left) / rect.width;
    const newTime = percent * duration;
    console.log("Seek to:", newTime);
    sendCommand({ seek: newTime });
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const percent = (e.clientX - rect.left) / rect.width;
    setHoverTime(percent * duration);
  };

  const handleMouseLeave = () => {
    setHoverTime(null);
  };

  const requestRef = useRef<number>(null);

  console.log("component", currentTime, duration, isPlaying);
  useEffect(() => {
    console.log("use effect", currentTime, duration, isPlaying);
    function step(timestamp: number) {
      console.log("step", timestamp, currentTime, duration, isPlaying);
      if (!isPlaying) {
        setProgressPercent((currentTime / duration) * 100);
        return;
      }
      const diff = timestamp / 1000 - currentTime;
      if (diff >= duration) {
        setProgressPercent(100);
        return;
      }

      setProgressPercent((diff / duration) * 100);
      // setTimeRemaining(totalDuration + startTime - timestamp);
      requestRef.current = requestAnimationFrame(step);
    }
    requestRef.current = requestAnimationFrame(step);
    return () => {
      if (requestRef.current) {
        cancelAnimationFrame(requestRef.current);
      }
    };
  }, [currentTime, duration, isPlaying]);

  return (
    <div className="ap-container">
      {/* Play/Pause Button */}
      <div className="ap-play-wrap">
        <button
          onClick={
            isPlaying ? () => sendCommand("pause") : () => sendCommand("play")
          }
          className="ap-play-button"
        >
          {isPlaying ? <img src={pauseIcon} /> : <img src={playIcon} />}
        </button>
      </div>

      {/* Progress Bar */}
      <div
        className="ap-progress-wrap"
        onClick={handleProgressClick}
        onMouseMove={handleMouseMove}
        onMouseLeave={handleMouseLeave}
      >
        {/* Background track (light gray, thin) */}
        <div className="ap-track-bg" />

        {/* Played part (dark gray, thin) */}
        <div className="ap-played" style={{ width: `${progressPercent}%` }} />

        {/* Highlight Range (yellow, thin, overlaps background) */}
        {highlightStart !== undefined && highlightEnd !== undefined && (
          <div
            className="ap-highlight"
            style={{
              left: `${highlightStartPercent}%`,
              right: `${100 - highlightEndPercent}%`,
            }}
          />
        )}

        {/* Current Position Indicator (large round circle, overlaps progress bar) */}
        <div className="ap-thumb" style={{ left: `${progressPercent}%` }} />

        {/* Hover Indicator */}
        {hoverTime !== null && (
          <div
            className="ap-hover-dot"
            style={{ left: `${(hoverTime / duration) * 100}%` }}
          />
        )}
      </div>

      {/* Time Display */}
      <div className="ap-time">
        <span>{formatTime((progressPercent * duration) / 100)}</span>
        <span>{formatTime(duration)}</span>
      </div>
    </div>
  );
}

function Game({
  username,
  onLogout,
}: {
  username: string;
  onLogout: () => void;
}) {
  const [gameState, setGameState] = useState<GameStateUpdate | null>(null);
  const [players, setPlayers] = useState<Map<string, PlayerState>>(new Map());
  const [startTime, setStartTime] = useState<number>(performance.now() / 1000);
  const [settings, setSettings] = useState<GameSettings | null>(null);
  const [playbackState, setPlaybackState] = useState<PlaybackState | null>(
    null,
  );
  const [playbackStartTime, setPlaybackStartTime] = useState<number | null>(
    null,
  );

  const wsRef = useRef<WebSocket | null>(null);

  const sendMessage = (message: ServerBoundPacket) => {
    if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
      wsRef.current.send(JSON.stringify(message));
    }
  };

  const handleServerMessage = (packet: ClientBoundPacket) => {
    switch (packet.type) {
      case "update_players":
        setPlayers((prev) =>
          handlePlayerUpdate(prev, new Map(Object.entries(packet.data))),
        );
        break;

      case "update_game_state":
        setGameState(packet.data);
        if (
          packet.data.state === "guessing" ||
          packet.data.state === "listening"
        ) {
          setStartTime(
            performance.now() / 1000 -
              packet.data.params.total_duration +
              packet.data.params.time_remaining,
          );
        }
        break;

      case "update_settings":
        setSettings(packet.data);
        break;

      case "playback_state":
        console.log("new state", packet.data);
        setPlaybackState(packet.data);
        setPlaybackStartTime(
          packet.data.state === "playing" ? performance.now() / 1000 : null,
        );
        break;
    }
  };

  useEffect(() => {
    const ws = new WebSocket("ws://" + location.host + "/ws");
    wsRef.current = ws;

    ws.onopen = () => {
      sendMessage({ type: "join", data: { username } });
    };

    ws.onmessage = (event) => {
      const packet: ClientBoundPacket = JSON.parse(event.data);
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
        wsRef.current.close();
        wsRef.current = null;
      }
    };
  }, [username]);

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

  const handleBuzz = () => {
    sendMessage({ type: "buzz" });
  };

  const handlePlayerGuessed = () => {
    if (performance.now() / 1000 - startTime > 0.5) {
      sendMessage({ type: "player_guessed" });
    }
  };

  const computePlayerScore = (
    name: string,
    playerState: PlayerState,
  ): PlayerScore => {
    const { scores, online, confirmed } = playerState;
    const total = scores.reduce((sum, [, value]) => sum + value, 0);
    let last = 0.0;
    if (
      scores.length > 0 &&
      scores[scores.length - 1][0] === gameState.round - 1
    ) {
      last = scores[scores.length - 1][1];
    }
    const state = confirmed ? "confirmed" : online ? "online" : "offline";

    return { name, total, last, state };
  };

  return (
    <>
      <header className="game-header">
        <h1>Guess the Song</h1>
        <div className="player-info">
          <div onClick={onLogout}>{username}</div>
          {gameState.state == "waiting_on_round_start" && (
            <SettingsDialog
              settings={settings}
              onSubmit={(settings) =>
                sendMessage({ type: "update_settings", data: settings })
              }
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
                <div>
                  {playbackState !== null && (
                    <AudioPlayer
                      currentTime={
                        +(playbackStartTime
                          ? playbackStartTime - playbackState.position
                          : playbackState.position)
                      }
                      duration={
                        gameState.params.last_round_answer.track_duration
                      }
                      isPlaying={playbackState.state === "playing"}
                      sendCommand={(state) => {
                        sendMessage({ type: "playback_command", data: state });
                      }}
                      highlightStart={
                        gameState.params.last_round_answer.segment_start
                      }
                      highlightEnd={
                        gameState.params.last_round_answer.segment_start +
                        gameState.params.last_round_answer.segment_duration
                      }
                    />
                  )}
                </div>
                <hr />
                <ScoreSelector
                  handleSubmitScore={(score) =>
                    sendMessage({ type: "submit_score", data: { score } })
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
                {Array.from(players.entries()).map(([name, playerState]) => {
                  return (
                    <ScoreRow
                      key={name}
                      player={computePlayerScore(name, playerState)}
                    />
                  );
                })}
              </div>
            </div>
            <hr />
            <h2>Ready to start round {gameState.round + 1}?</h2>
            <button
              onClick={() => sendMessage({ type: "start_round" })}
              className="primary-button"
              style={{
                filter: players.get(username)!.confirmed
                  ? "brightness(70%)"
                  : "brightness(100%)",
              }}
            >
              Start Round {getConfirmationCount(players)}
            </button>
          </div>
        )}

        {gameState.state === "listening" && (
          <div className="game-state listening">
            <h1>Round {gameState.round}</h1>
            <h2>Listen to the song</h2>
            <RadialProgressBar
              startTime={startTime}
              totalDuration={gameState.params.total_duration}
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
              totalDuration={gameState.params.total_duration}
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
            <RadialProgressBar
              startTime={startTime}
              totalDuration={gameState.params.total_duration}
            >
              {gameState.params.player === username ? (
                <button
                  onClick={handlePlayerGuessed}
                  className="inside-radial-progress-bar"
                  style={{ background: "hsla(56, 50%, 50%, 1.00)" }}
                >
                  Done
                </button>
              ) : (
                <button
                  onClick={handleBuzz}
                  onTouchStart={handleBuzz}
                  className="inside-radial-progress-bar"
                  style={{ background: "hsla(9, 50%, 50%, 1.00)" }}
                >
                  Buzz
                </button>
              )}
            </RadialProgressBar>
            <RemainingTime
              startTime={startTime}
              totalDuration={gameState.params.total_duration}
            />
            <div className="buzz-time">
              Buzzed after {gameState.params.time_to_buzz.toFixed(3)}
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
              onClick={() => sendMessage({ type: "show_answer" })}
              className="primary-button"
              style={{
                filter: players.get(username)!.confirmed
                  ? "brightness(70%)"
                  : "brightness(100%)",
              }}
            >
              Show Answer {getConfirmationCount(players)}
            </button>
            <button
              onClick={() => sendMessage({ type: "request_replay" })}
              className="secondary-button"
            >
              Replay Song
            </button>
          </div>
        )}
      </div>
    </>
  );
}

function App() {
  const [username, setUsername] = useState<string | null>(null);

  const handleJoin = (formData: FormData) => {
    const username = formData.get("username")?.toString().trim();
    if (username) {
      setUsername(username);
    }
  };

  if (username === null) {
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

  return (
    <div className="app">
      <Game username={username} onLogout={() => setUsername(null)} />
    </div>
  );
}

export default App;
