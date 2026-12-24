import type { WatchState } from "@app/client";
import { timeLeft } from "../format.ts";

type Props = { watch: WatchState | null | undefined };

/** How far a video was watched. `WatchNote` says the same in words. */
export function WatchBar({ watch }: Props) {
  if (!watch?.positionMs || !watch.durationMs) return null;
  const share = Math.min(1, watch.positionMs / watch.durationMs);
  return (
    <span className="watch-bar" aria-hidden="true">
      <span style={{ width: `${share * 100}%` }} />
    </span>
  );
}

export function WatchNote({ watch }: Props) {
  if (watch?.watched) return <span className="good">Watched</span>;
  if (!watch?.positionMs) return null;
  const { positionMs, durationMs } = watch;
  return <span>{durationMs ? timeLeft(durationMs - positionMs) : "Partly watched"}</span>;
}
