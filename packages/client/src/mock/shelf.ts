import type {
  LibraryItem, MetaPreview, TitleState, Video, WatchItem, WatchState,
} from "../generated/api.ts";
import { EPISODES } from "./data.ts";

/** What is saved about one title. */
export type Saved = {
  meta: MetaPreview;
  addedAt: number | null;
  hidden: boolean;
  watch: Record<string, WatchState>;
};

/** Positions shorter than this are not worth resuming. */
const LEAST_MS = 30_000;
const WATCHED_SHARE = 0.9;

const today = () => new Date().toISOString().slice(0, 10);
const released = (video: Video) => !video.released || video.released.slice(0, 10) <= today();
/** The episodes that count, or the film itself. */
const videosOf = ({ kind, id }: MetaPreview) =>
  kind === "series" ? EPISODES.filter((v) => v.season && released(v)) : [{ id }];

export function labelOf(videoId: string): string | null {
  const video = EPISODES.find((v) => v.id === videoId);
  return video ? `S${video.season} E${video.episode} · ${video.title}` : null;
}

/** The library as the app keeps it, only in memory. */
export class Shelf {
  #titles = new Map<string, Saved>();

  constructor(saved: Saved[]) {
    for (const title of saved) this.#titles.set(`${title.meta.kind}/${title.meta.id}`, title);
  }

  state(metaKind: string, metaId: string): TitleState {
    const saved = this.#titles.get(`${metaKind}/${metaId}`);
    return { metaKind, metaId, inLibrary: !!saved?.addedAt, videos: { ...saved?.watch } };
  }

  setInLibrary(meta: MetaPreview, added: boolean) {
    this.#title(meta).addedAt = added ? Date.now() : null;
  }

  setWatched(meta: MetaPreview, videoIds: string[], watched: boolean) {
    const { watch } = this.#title(meta);
    for (const id of videoIds) {
      if (watched) watch[id] = this.#state(0, null, true);
      else delete watch[id];
    }
  }

  clearHistory() {
    for (const [key, title] of this.#titles) {
      if (title.addedAt) Object.assign(title, { hidden: false, watch: {} });
      else this.#titles.delete(key);
    }
  }

  keys(): [kind: string, id: string][] {
    return [...this.#titles.values()].map(({ meta }) => [meta.kind, meta.id]);
  }

  clear() {
    this.#titles.clear();
  }

  hide(kind: string, id: string) {
    const saved = this.#titles.get(`${kind}/${id}`);
    if (saved) saved.hidden = true;
  }

  record(meta: MetaPreview, videoId: string, positionMs: number, durationMs: number) {
    const saved = this.#title(meta);
    const finished = positionMs >= durationMs * WATCHED_SHARE;
    if (positionMs < LEAST_MS) return;
    saved.hidden = false;
    saved.watch[videoId] = this.#state(finished ? 0 : positionMs, durationMs, finished);
  }

  /** The episode a series opens with. */
  toOpen(kind: string, id: string): string {
    const saved = this.#titles.get(`${kind}/${id}`);
    return (saved && this.#next(saved)?.id) ?? "e1-1";
  }

  library(): LibraryItem[] {
    return [...this.#titles.values()].flatMap((title) => {
      const { meta, addedAt, watch } = title;
      if (!addedAt) return [];
      const videos = videosOf(meta);
      const seen = Object.values(watch);
      const next = this.#next(title) ?? (seen.length ? undefined : videos[0]);
      return {
        meta, addedAt, nextVideoId: next?.id ?? null, nextLabel: next ? labelOf(next.id) : null,
        watchedAt: seen.length ? Math.max(...seen.map((w) => w.updatedAt)) : null,
        watch: next ? watch[next.id] ?? null : null,
        progress: !seen.length ? "new"
          : videos.every((v) => watch[v.id]?.watched) ? "watched" : "inProgress",
      };
    });
  }

  continueWatching(): WatchItem[] {
    const newest = ({ watch }: Saved) => Math.max(...Object.values(watch).map((w) => w.updatedAt));
    return [...this.#titles.values()].filter((title) => !title.hidden && this.#next(title))
      .sort((a, b) => newest(b) - newest(a))
      .map((title) => {
        const { id } = this.#next(title)!;
        return { meta: title.meta, videoId: id, label: labelOf(id), watch: title.watch[id] ?? null };
      });
  }

  /** The video to go on with after the one watched last. */
  #next({ meta, watch }: Saved): { id: string } | undefined {
    const videos = videosOf(meta);
    const last = Object.entries(watch).sort(([, a], [, b]) => b.updatedAt - a.updatedAt)[0];
    if (!last) return undefined;
    const [id, state] = last;
    return state.watched ? videos[videos.findIndex((v) => v.id === id) + 1] : { id };
  }

  #title(meta: MetaPreview): Saved {
    const key = `${meta.kind}/${meta.id}`;
    const saved = this.#titles.get(key) ?? { meta, addedAt: null, hidden: false, watch: {} };
    this.#titles.set(key, saved);
    return saved;
  }

  #state(positionMs: number, durationMs: number | null, watched: boolean): WatchState {
    return { positionMs, durationMs, watched, updatedAt: Date.now() };
  }
}
