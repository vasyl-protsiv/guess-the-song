import { useEffect, useRef, useState } from "react";

export default function BuzzButton({
    size = 80,           // outer diameter
    thickness = 10,       // ring thickness
    duration = 5000,      // ms
    autoStart = false,
    onBuzz,
    onComplete
}) {
    const [elapsed, setElapsed] = useState(0);
    const runningRef = useRef(false);
    const rafRef = useRef();
    const startRef = useRef();

    // ring geometry
    const r = 45;
    const C = 2 * Math.PI * r;
    const progress = Math.min(1, elapsed / duration);
    const offset = C * (1 - progress); // goes from full circle → 0

    function start() {
        if (runningRef.current) return;
        runningRef.current = true;
        startRef.current = performance.now();
        rafRef.current = requestAnimationFrame(tick);
    }

    function stop() {
        runningRef.current = false;
        cancelAnimationFrame(rafRef.current);
    }

    function tick(ts) {
        if (!runningRef.current) return;
        const e = Math.min(duration, ts - startRef.current);
        setElapsed(e);
        if (e >= duration) {
            stop();
            onComplete?.();
            return;
        }
        rafRef.current = requestAnimationFrame(tick);
    }

    useEffect(() => {
        if (autoStart) start();
        return () => cancelAnimationFrame(rafRef.current);
    }, [autoStart]);

    const px = size;
    const inner = px - 2 * thickness;

    return (
        <div style={{ position: "relative", width: px, height: px }}>
            {/* circular progress ring */}
            <svg
                viewBox="0 0 100 100"
                style={{
                    // position: "absolute",
                    inset: 0,
                    transform: "rotate(-90deg)", // start ring at top
                }}
            >
                <circle
                    cx={size / 2}
                    cy={size / 2}
                    r={r}
                    fill="none"
                    stroke="rgba(255,255,255,0.15)" // track
                    strokeWidth={thickness}
                />
                <circle
                    cx={size / 2}
                    cy={size / 2}
                    r={r}
                    fill="none"
                    stroke="#4ade80" // green
                    strokeWidth={thickness}
                    strokeLinecap="round"
                    strokeDasharray={C}
                    strokeDashoffset={offset}
                    style={{
                        transition: "stroke-dashoffset 0.05s linear",
                    }}
                />
            </svg>

            {/* main button */}
            <button
                onClick={() => {
                    onBuzz?.();
                    start();
                }}
                style={{
                    position: "relative",
                    zIndex: 1,
                    width: inner,
                    height: inner,
                    borderRadius: "50%",
                    border: "none",
                    background: "radial-gradient(circle at 30% 30%, #ff6a61, #ff3b30)",
                    color: "#fff",
                    fontWeight: 800,
                    fontSize: inner * 0.18,
                    letterSpacing: "0.06em",
                    cursor: "pointer",
                    display: "grid",
                    placeItems: "center",
                    boxShadow: "0 10px 30px rgba(255,59,48,0.35)",
                }}
            >
                <div style={{ textAlign: "center", lineHeight: 1 }}>
                    <div>BUZZ</div>
                    <div
                        style={{
                            marginTop: 6,
                            fontWeight: 700,
                            fontVariantNumeric: "tabular-nums",
                            fontSize: inner * 0.12,
                        }}
                    >
                        {(elapsed / 1000).toFixed(1)}s
                    </div>
                </div>
            </button>
        </div>
    );
}
