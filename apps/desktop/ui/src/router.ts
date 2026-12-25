import { useSyncExternalStore } from "react";

export type Route =
  | { page: "home" | "library" | "addons" | "profiles" | "settings" | "notices" | "player" }
  | { page: "discover"; installId?: string; kind?: string; id?: string }
  | { page: "search"; text: string }
  | { page: "title"; kind: string; id: string; videoId: string | null }
  | { page: "addonList"; installId: string; kind: string; id: string }
  | { page: "youtube"; id: string; name: string };

const PLAIN = ["library", "addons", "profiles", "settings", "notices", "player"] as const;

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
  addonList: (installId: string, kind: string, id: string) => join("addon-list", installId, kind, id),
  youtube: (id: string, name: string) => join("youtube", id, name),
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
  if (page === "addon-list" && a && b && c) return { page: "addonList", installId: a, kind: b, id: c };
  // It becomes part of an address.
  if (page === "youtube" && /^[\w-]{11}$/.test(a ?? "")) return { page, id: a!, name: b ?? "" };
  return { page: PLAIN.find((plain) => plain === page) ?? "home" };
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

/** What the address should be after the step back that is under way. */
let arriveAt: string | null = null;

addEventListener("popstate", () => {
  if (arriveAt) history.replaceState(history.state, "", `#${arriveAt}`);
  arriveAt = null;
  moved(() => read(place.path, true));
});

export function go(path: string) {
  location.hash = path;
}

/** Changes the address without adding a step. */
export function replace(path: string) {
  if (path === place.path) return;
  const route = parse(path);
  // Another kind of page is a new page, although there is no way back from it.
  if (route.page !== place.route.page) {
    history.replaceState({ key: ++newest, from: place.from } satisfies Entry, "", `#${path}`);
    return moved(() => ({ ...read(place.from, true), returned: false }));
  }
  history.replaceState(history.state, "", `#${path}`);
  place = { ...place, path, route };
  for (const listener of listeners) listener();
}

/** Goes to an address, by going back when it, or a page that stands for it, came before. */
export function goBackTo(path: string, before: string | null = path) {
  if (place.from !== before) return replace(path);
  arriveAt = path;
  history.back();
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
