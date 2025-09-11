import { useState, useRef, useEffect } from "react";
import "./TimerButton.css";

export default function TimerButton({ duration = 10/* seconds */, size = 180, onClick, startTimestamp = null, children, background = "#0ea5a4" }) {
    const [running, setRunning] = useState(false);
    const [elapsed, setElapsed] = useState(0);
    const requestRef = useRef();
    const startRef = useRef(startTimestamp);

    const strokeThickness = 12;

    const radius = (size - strokeThickness) / 2; // leave space for stroke
    const circumference = 2 * Math.PI * radius;

    useEffect(() => {
        if (!running) {
            cancelAnimationFrame(requestRef.current);
            return;
        }

        function step(timestamp) {
            if (!startRef.current) startRef.current = timestamp - elapsed * 1000;
            const diff = (timestamp - startRef.current) / 1000;
            if (diff >= duration) {
                setElapsed(duration);
                setRunning(false);
                startRef.current = null;
                cancelAnimationFrame(requestRef.current);
                return;
            }
            setElapsed(diff);
            requestRef.current = requestAnimationFrame(step);
        }

        requestRef.current = requestAnimationFrame(step);
        return () => cancelAnimationFrame(requestRef.current);
    }, [running]);

    // Reset startRef when elapsed changes due to external actions
    useEffect(() => {
        if (!running) startRef.current = null;
    }, [running, elapsed]);

    const progress = Math.min(elapsed / duration, 1);
    const dashoffset = circumference * (1 - progress);

    const label = startRef.current ? elapsed.toFixed(1) : "Buzz";


    // function handleClick() {
    //     if (elapsed >= duration) {
    //         // restart
    //         setElapsed(0);
    //         startRef.current = null;
    //         setRunning(true);
    //     } else {
    //         setRunning(r => !r);
    //     }
    // }

    return (
        <div
            className="timer-wrapper"
            style={{ width: size, height: size }}
        >
            <svg
                className="progress-ring"
                width={size}
                height={size}
                viewBox={`0 0 ${size} ${size}`}
            >
                <defs>
                    <linearGradient id="ringGradient" x1="0%" y1="0%" x2="100%" y2="0%">
                        <stop offset="0%" stopColor="#4ADE80" />
                        <stop offset="100%" stopColor="#06B6D4" />
                    </linearGradient>
                </defs>

                {/* Background track */}
                {running && <circle
                    className="ring-track"
                    cx={size / 2}
                    cy={size / 2}
                    r={radius}
                    stroke="#e6e6e6"
                    strokeWidth={strokeThickness}
                    fill="none"
                />}

                {/* Progress ring; rotate so start at top */}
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
                        transition: running ? "stroke-dashoffset 0.1s linear" : "stroke-dashoffset 0.2s ease"
                    }}
                />
            </svg>

            <button
                className="round-button"
                // className="buzz"
                onClick={() => { onClick(); setRunning(true) }}
                aria-pressed={running}
                style={{ width: size - 2 * strokeThickness, height: size - 2 * strokeThickness, background }}
            >
                <div className="timer-label">
                    {children ?? <>
                        <div className="time">{label}</div>
                        <div className="sub">{running ? "Pause" : elapsed >= duration ? "Restart" : "Start"}</div>
                    </>}
                </div>
            </button>
        </div>
    );
}
