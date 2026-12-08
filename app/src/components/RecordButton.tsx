import { useEffect, useState } from "react";
import { api, clock, errorText, type RecordingState } from "../api";

interface Props {
  state: RecordingState;
  onError: (message: string) => void;
}

/** Record / Stop with a live timer, at the start of the toolbar. */
export function RecordButton({ state, onError }: Props) {
  const [busy, setBusy] = useState(false);
  const elapsed = useElapsed(state);

  async function toggle() {
    setBusy(true);
    try {
      if (state.recording) await api.stopRecording();
      else await api.startRecording();
    } catch (e) {
      onError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  const time = state.paused ? "Paused" : clock(elapsed);
  return (
    <button
      className={`record${state.recording ? " active" : ""}`}
      onClick={toggle}
      disabled={busy}
      aria-label={state.recording ? `Stop recording · ${time}` : undefined}
    >
      {state.recording ? (
        <>
          <span className="stop-square" />
          <span className="record-label">Stop</span>
          <span className="record-time">{time}</span>
        </>
      ) : busy ? (
        <>
          <span className="spinner" />
          <span className="record-label">Starting…</span>
        </>
      ) : (
        <>
          <span className="rec-dot" />
          <span className="record-label">Record meeting</span>
        </>
      )}
    </button>
  );
}

/** Milliseconds recorded so far, ticking locally between state updates. */
export function useElapsed(state: RecordingState): number {
  const [now, setNow] = useState(() => Date.now());
  // Last known elapsed time from Rust, and when we learned it.
  const [anchor, setAnchor] = useState(() => ({ at: Date.now(), elapsed: state.elapsed_ms }));

  useEffect(() => {
    setAnchor({ at: Date.now(), elapsed: state.elapsed_ms });
  }, [state.elapsed_ms, state.recording, state.paused]);

  // Paused, the clock stands still at what Rust last said.
  const ticking = state.recording && !state.paused;
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [ticking]);

  if (!state.recording) return 0;
  return ticking ? anchor.elapsed + Math.max(0, now - anchor.at) : anchor.elapsed;
}
