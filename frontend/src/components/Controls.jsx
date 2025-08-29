export default function Controls({ onBuzz, onStart, onEnd, disabled }) {
  return (
    <div>
      <h3>Controls</h3>
      <button onClick={onBuzz} disabled={disabled}>Buzz!</button>
      <button onClick={onStart} disabled={disabled}>Start Round</button>
      <button onClick={onEnd} disabled={disabled}>End Round</button>
    </div>
  );
}

