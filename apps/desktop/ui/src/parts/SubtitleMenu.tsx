import { useRef } from "react";
import type { Track } from "@app/client";
import { delayName, languageName, trackName } from "../format.ts";
import { Menu, type Group } from "./Menu.tsx";

const FILES = ".srt,.vtt,.ass,.ssa,.sub";
const DELAY_STEP_MS = 100;
const SIZE_STEP = 10;

export function SubtitleMenu({ tracks, delayMs, size, select, shift, resize, openFile, onOpen }: {
  tracks: Track[];
  delayMs: number;
  size: number;
  select: (trackId: string | null) => void;
  /** Without a number the delay is taken away. */
  shift: (byMs?: number) => void;
  resize: (by: number) => void;
  openFile: (file: File) => void;
  onOpen: (open: boolean) => void;
}) {
  const input = useRef<HTMLInputElement>(null);
  const chosen = tracks.find((track) => track.selected);
  const loading = tracks.some((track) => track.state === "loading");
  const actions: Record<string, () => void> = {
    file: () => input.current?.click(),
    earlier: () => shift(-DELAY_STEP_MS), later: () => shift(DELAY_STEP_MS), reset: () => shift(),
    smaller: () => resize(-SIZE_STEP), larger: () => resize(SIZE_STEP),
  };
  return (
    <>
      <Menu
        label="Subtitles"
        value={chosen || !loading ? trackName(chosen) : "Loading"}
        groups={[
          { name: "Subtitles", items: [{ key: "track:", name: "Off", chosen: !chosen }] },
          ...byLanguage(tracks),
        ]}
        foot={[
          { heading: `Delay: ${delayName(delayMs)}`, items: [
            { key: "earlier", name: "Earlier", stays: true },
            { key: "later", name: "Later", stays: true },
            { key: "reset", name: "Reset delay", stays: true, off: delayMs === 0 },
          ] },
          { heading: `Size: ${size}%`, items: [
            { key: "smaller", name: "Smaller", stays: true, off: size <= 50 },
            { key: "larger", name: "Larger", stays: true, off: size >= 300 },
          ] },
          { name: "More subtitles", items: [{ key: "file", name: "Open a file" }] },
        ]}
        choose={(key) => {
          const [, track] = /^track:(.*)$/.exec(key) ?? [];
          if (track === undefined) actions[key]?.();
          else select(track || null);
        }}
        onOpen={onOpen}
      />
      <input
        ref={input}
        type="file"
        accept={FILES}
        hidden
        onChange={(event) => {
          const [file] = event.target.files ?? [];
          // Otherwise picking the same file again would go unnoticed.
          event.target.value = "";
          if (file) openFile(file);
        }}
      />
    </>
  );
}

/** The chosen language first, then those in the video in its order, then the alphabet. */
function byLanguage(tracks: Track[]): Group[] {
  const groups = new Map<string, Track[]>();
  for (const track of tracks) {
    const language = track.language ? languageName(track.language) : "Other";
    groups.set(language, [...(groups.get(language) ?? []), track]);
  }
  const place = ([language, group]: [string, Track[]]) =>
    group.some((t) => t.selected) ? 0 : group.some((t) => t.source === "file") ? 1
      : language === "Other" ? 3 : 2;
  return [...groups].sort((a, b) => place(a) - place(b) || (place(a) === 2 ? a[0].localeCompare(b[0]) : 0))
    .map(([heading, group]) => ({ heading, items: group.map((track) => ({
      key: `track:${track.id}`, name: trackName(track), chosen: track.selected, note: about(track),
    })) }));
}

function about({ source, state }: Track): string {
  const from = source === "file" ? "In the video" : source === "yours" ? "Your file" : source;
  const now = { ready: "", loading: ". Loading", failed: ". Could not be loaded" }[state];
  return from + now;
}
