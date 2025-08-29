export default function PlayerList({ players }) {
  return (
    <div>
      <h3>Players</h3>
      <ul>
        {Object.keys(players).map(username => (
          <li key={username}>{username}</li>
        ))}
      </ul>
    </div>
  );
}

