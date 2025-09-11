import TimerButton from "./TimerButton.jsx";


export default function Controls({ state, onBuzz, onStart, onShow, disabled }) {
  // <div>
  //   <h3>Controls</h3>
  //   <button onClick={onBuzz} disabled={disabled}>Buzz!</button>
  //   <button onClick={onStart} disabled={disabled}>Start Round</button>
  //   <button onClick={onEnd} disabled={disabled}>End Round</button>
  // </div>
  switch (state) {
    case "waiting_start":
      return <TimerButton onClick={onStart} background="#2D9CDB">
        <div className="time">Start Round</div>
      </TimerButton>

    // return (
    //   <button onClick={onStart} disabled={disabled}>
    //     Start Round
    //   </button>
    // );

    case "listening":
      return <TimerButton onClick={onBuzz} duration={6} />

      return (
        <button className="buzz" style={{ fontSize: "2rem" }} onClick={onBuzz} disabled={disabled}>
          BUZZ!
        </button>
      );

    case "guessing":
      return <TimerButton onClick={onBuzz} duration={6}>
        <div></div>
      </TimerButton>
      return (
        <div>
          <button className="buzz" style={{ fontSize: "2rem" }} onClick={onBuzz} disabled>
            BUZZED
          </button>
          <p>Waiting for guess…</p>
        </div>
      );

    case "waiting_answer":
      return (
        <button onClick={onShow} disabled={disabled}>
          Reveal Answer
        </button>
      );

    case "scoring":
      return (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const points = parseInt(new FormData(e.target).get("points"), 10);
            onScoring(points);
          }}
        >
          <label>Points: </label>
          <input type="number" name="points" min="0" max="10" />
          <button type="submit">Submit</button>
        </form>
      );

    default:
      return null;
  }
}

