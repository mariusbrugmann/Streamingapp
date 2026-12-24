import { useEffect, useRef, useState, type PointerEvent } from "react";
import { clock } from "../format.ts";

/** Close enough to count as having arrived. Videos can only start at certain pictures. */
const ARRIVED_MS = 3000;
const GIVE_UP_MS = 5000;

/** The chosen position, until the player has got there. */
export function useSeek(positionMs: number, video: string, seek: (ms: number) => void) {
  const [wanted, setWanted] = useState<{ ms: number; video: string } | null>(null);
  const waiting = wanted?.video === video ? wanted.ms : null;
  useEffect(() => {
    if (waiting === null) return;
    if (Math.abs(positionMs - waiting) < ARRIVED_MS) setWanted(null);
  }, [positionMs, waiting]);
  useEffect(() => {
    if (!wanted) return;
    const wait = setTimeout(() => setWanted(null), GIVE_UP_MS);
    return () => clearTimeout(wait);
  }, [wanted]);
  return {
    positionMs: waiting ?? positionMs,
    seek(ms: number) {
      setWanted({ ms, video });
      seek(ms);
    },
  };
}

export function Scrubber({ positionMs, durationMs, bufferedMs, seek }: {
  positionMs: number;
  /** Null while it is unknown. Then there is no place to go to. */
  durationMs: number | null;
  bufferedMs: number;
  seek: (ms: number) => void;
}) {
  const bar = useRef<HTMLDivElement>(null);
  const [dragged, setDragged] = useState<number | null>(null);
  const at = Math.min(dragged ?? positionMs, durationMs ?? Infinity);
  const share = (ms: number) => `${durationMs ? Math.min(100, (ms / durationMs) * 100) : 0}%`;

  const read = (event: PointerEvent) => {
    const box = bar.current!.getBoundingClientRect();
    const part = (event.clientX - box.left) / box.width;
    return Math.round(Math.min(1, Math.max(0, part)) * (durationMs ?? 0));
  };
  return (
    <div className="scrubber">
      <span>{clock(at)}</span>
      <div
        ref={bar}
        className="track"
        role="slider"
        tabIndex={0}
        aria-label="Position"
        aria-valuemin={0}
        aria-valuemax={Math.round((durationMs ?? at) / 1000)}
        aria-valuenow={Math.round(at / 1000)}
        aria-valuetext={durationMs === null ? `${clock(at)}, length unknown`
          : `${clock(at)} of ${clock(durationMs)}`}
        onPointerDown={(event) => {
          if (event.button !== 0 || durationMs === null) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          setDragged(read(event));
        }}
        onPointerMove={(event) => dragged !== null && setDragged(read(event))}
        onPointerUp={(event) => {
          if (dragged === null) return;
          setDragged(null);
          seek(read(event));
        }}
        onPointerCancel={() => setDragged(null)}
      >
        <span className="buffered" style={{ width: share(bufferedMs) }} />
        <span className="played" style={{ width: share(at) }} />
        <span className="handle" style={{ left: share(at) }} />
      </div>
      <span>{durationMs === null ? "–:––" : clock(durationMs)}</span>
    </div>
  );
}
