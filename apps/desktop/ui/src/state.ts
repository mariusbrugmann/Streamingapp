import { createContext, useCallback, useContext, useState, useSyncExternalStore } from "react";
import {
  toAppError, type Client, type MetaPreview, type Settings, type State,
} from "@app/client";
import { usePlace } from "./router.ts";

export const ClientContext = createContext<Client | null>(null);

export function useClient(): Client {
  const client = useContext(ClientContext);
  if (!client) throw new Error("There is no client here.");
  return client;
}

/** Part of the app's state. It must be picked, not built, or it always looks changed. */
export function useApp<T>(pick: (state: State) => T): T {
  const client = useClient();
  return useSyncExternalStore(client.subscribe, () => pick(client.state()));
}

export function useProfileName(): string {
  return useApp((s) => s.profiles.find((profile) => profile.active)?.name ?? "");
}

/** What the settings become once everything asked for is saved. */
let wanted: Settings | null = null;
let saving: Promise<unknown> = Promise.resolve();
const watchers = new Set<() => void>();

function want(settings: Settings | null) {
  wanted = settings;
  for (const watcher of watchers) watcher();
}

/**
 * The settings, and a way to change them. Changes are saved one after the other, each on top
 * of the one before, so that none is lost. A refused one goes back.
 */
export function useSettings(): [Settings, (change: (now: Settings) => Settings) => void] {
  const client = useClient();
  const saved = useApp((s) => s.settings);
  const shown = useSyncExternalStore((watcher) => {
    watchers.add(watcher);
    return () => void watchers.delete(watcher);
  }, () => wanted);
  const change = useCallback((next: (now: Settings) => Settings) => {
    const mine = next(wanted ?? client.state().settings);
    want(mine);
    saving = saving.then(async () => {
      const worked = await attempt(client.updateSettings(mine));
      if (!worked || wanted === mine) want(null);
    });
  }, [client]);
  return [shown ?? saved, change];
}

const kept = new Map<string, unknown>();

/** State that is still there after going away and back. */
export function useKept<T>(name: string, initial: T): [T, (value: T) => void] {
  const id = `${usePlace().key}:${name}`;
  const [, redraw] = useState(0);
  const value = kept.has(id) ? (kept.get(id) as T) : initial;
  const set = useCallback((next: T) => {
    kept.set(id, next);
    redraw((n) => n + 1);
  }, [id]);
  return [value, set];
}

const previews = new Map<string, MetaPreview>();

/** Keeps what a poster already knows, for showing while details load. */
export function rememberPreview(item: MetaPreview) {
  previews.set(`${item.kind}/${item.id}`, item);
}

/** For when all data was deleted. */
export function forgetPages() {
  kept.clear();
  previews.clear();
  opened = null;
}

export function knownPreview(kind: string, id: string): MetaPreview | undefined {
  return previews.get(`${kind}/${id}`);
}

let problem: string | null = null;
const listeners = new Set<() => void>();

export function setProblem(message: string | null) {
  problem = message;
  for (const listener of listeners) listener();
}

export function useProblem(): string | null {
  return useSyncExternalStore((listener) => {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  }, () => problem);
}

/** Runs a command and shows what went wrong. Says whether it worked. */
export async function attempt(work: Promise<unknown>): Promise<boolean> {
  try {
    await work;
    setProblem(null);
    return true;
  } catch (error) {
    setProblem(toAppError(error).message);
    return false;
  }
}

/** The title whose page is open, or was before the player opened. */
let opened: { path: string; session: Promise<string> } | null = null;

export function closeTitle(client: Client) {
  // A title that never opened needs no closing.
  opened?.session.then((id) => client.closeStreamSession(id)).catch(() => {});
  opened = null;
}

/** Sources of this profile that are already there are used again, for example after the player. */
export function openTitle(
  client: Client, kind: string, id: string, videoId: string | null, name: string,
): Promise<string> {
  const profile = client.state().profiles.find((p) => p.active)?.id;
  const path = JSON.stringify([kind, id, videoId, profile]);
  if (opened?.path === path) return opened.session;
  closeTitle(client);
  const session = client.openStreamSession(kind, id, videoId, name).then((s) => s.sessionId);
  const mine = { path, session };
  opened = mine;
  session.catch(() => {
    if (opened === mine) opened = null;
  });
  return session;
}
