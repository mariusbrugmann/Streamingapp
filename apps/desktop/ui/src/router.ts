import { useSyncExternalStore } from "react";

export type Route =
  | { page: "home" | "addons" | "player" }
  | { page: "discover"; installId?: string; kind?: string; id?: string }
  | { page: "search"; text: string }
  | { page: "title"; kind: string; id: string; videoId: string | null };

/** One step in the browser's history. Replacing the address keeps the key. */
export type Place = {
  key: number;
  path: string;
  route: Route;
  /** The address before this one, if the app was already open. */
  from: string | null;
  /** Reached by going back or forward, so it should look as it did. */
  returned: boolean;
};

type Entry = { key: number; from: string | null };

export const paths = {
  title: (kind: string, id: string, videoId?: string | null) =>
    join("title", kind, id, ...(videoId ? [videoId] : [])),
  discover: (installId: string, kind: string, id: string) => join("discover", installId, kind, id),
  search: (text: string) => (text ? join("search", text) : "/search"),
};

function join(...parts: string[]): string {
  return `/${parts.map(encodeURIComponent).join("/")}`;
}

function parse(path: string): Route {
  let parts: string[];
  try {
    parts = path.split("/").slice(1).map(decodeURIComponent);
  } catch {
    return { page: "home" };
  }
  const [page, a, b, c] = parts;
  if (page === "discover") return { page, installId: a, kind: b, id: c };
  if (page === "search") return { page, text: a ?? "" };
  if (page === "title" && a && b) return { page, kind: a, id: b, videoId: c || null };
  if (page === "addons" || page === "player") return { page };
  return { page: "home" };
}

const currentPath = () => location.hash.slice(1) || "/";
const listeners = new Set<() => void>();
const leaving = new Set<(key: number) => void>();
let newest = Date.now();
let place = read(null, true);
history.scrollRestoration = "manual";

/** The current step. Links make steps the app has not marked yet. */
function read(from: string | null, returned: boolean): Place {
  let entry = history.state as Entry | null;
  if (!entry) {
    entry = { key: ++newest, from };
    history.replaceState(entry, "");
    returned = false;
  }
  const path = currentPath();
  return { ...entry, path, route: parse(path), returned };
}

function moved(next: () => Place) {
  for (const leave of leaving) leave(place.key);
  place = next();
  for (const listener of listeners) listener();
}

addEventListener("popstate", () => moved(() => read(place.path, true)));

export function go(path: string) {
  location.hash = path;
}

/** Changes the address without adding a step. */
export function replace(path: string) {
  if (path === place.path) return;
  history.replaceState(history.state, "", `#${path}`);
  place = { ...place, path, route: parse(path) };
  for (const listener of listeners) listener();
}

/** Goes to an address, by going back when it was the one before. */
export function goBackTo(path: string) {
  if (place.from === path) history.back();
  else replace(path);
}

/** Calls the listener just before the page changes. */
export function onLeave(listener: (key: number) => void) {
  leaving.add(listener);
  return () => void leaving.delete(listener);
}

export function currentPlace(): Place {
  return place;
}

export function usePlace(): Place {
  return useSyncExternalStore((listener) => {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  }, currentPlace);
}
