export default function Scoreboard({ players }) {
  return (
    <div>
      <h3>Scores</h3>
      <div>
        {Object.entries(players).map(([username, scores]) => (
          <div key={username} style={{border: "1px solid #eee", padding: "6px", margin: "4px"}}>
            <strong>{username}</strong>
            <div>{scores.length ? scores.join(", ") : "no scores"}</div>
          </div>
        ))}
      </div>
    </div>
  );
}

