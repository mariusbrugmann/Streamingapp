import type { Quality, StreamItem, TorrentActivity, Track, Warning } from "@app/client";

const KINDS: Record<string, string> = {
  movie: "Movies", series: "Series", channel: "Channels", tv: "TV", anime: "Anime",
};

export function kindName(kind: string): string {
  return KINDS[kind] ?? kind.charAt(0).toUpperCase() + kind.slice(1);
}

export function qualityName(quality: Quality): string {
  if (quality === "auto") return "Auto";
  if (quality === "lower") return "480p or lower";
  return linesName(quality);
}

export function linesName(lines: number): string {
  return lines === 2160 ? "4K" : `${lines}p`;
}

export function size(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`;
}

const languages = new Intl.DisplayNames(["en"], { type: "language", fallback: "code" });

export function languageName(code: string): string {
  try {
    return languages.of(code) ?? code;
  } catch {
    return code;
  }
}

/** The languages the app can tell apart. */
export const LANGUAGE_CODES = [
  "ara", "ben", "bos", "bul", "cat", "ces", "dan", "deu", "ell", "eng", "est", "eus", "fas",
  "fil", "fin", "fra", "glg", "heb", "hin", "hrv", "hun", "hye", "ind", "isl", "ita", "jpn",
  "kan", "kat", "kor", "lav", "lit", "mal", "mar", "mkd", "msa", "nld", "nor", "pol", "por",
  "ron", "rus", "sin", "slk", "slv", "spa", "sqi", "srp", "swe", "tam", "tel", "tha", "tur",
  "ukr", "urd", "vie", "zho",
];

export function trackName(track: Track | undefined): string {
  if (!track) return "Off";
  return track.label || (track.language ? languageName(track.language) : "Unnamed track");
}

/** Such as "0.3 s later". */
export function delayName(ms: number): string {
  if (!ms) return "In time";
  return `${(Math.abs(ms) / 1000).toFixed(1)} s ${ms > 0 ? "later" : "earlier"}`;
}

/** Reads the day an addon wrote. Anything else counts as unknown. */
export function releaseDay(released: string | null): Date | null {
  const day = /^\d{4}-\d{2}-\d{2}/.exec(released ?? "")?.[0];
  const date = new Date(`${day}T00:00:00`);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function dayName(date: Date): string {
  return date.toLocaleDateString(undefined, { dateStyle: "long" });
}

export function facts(item: StreamItem): string[] {
  const list = [
    item.resolution && linesName(item.resolution),
    item.hdr,
    item.videoCodec,
    item.audio,
    item.sizeBytes && size(item.sizeBytes),
    item.bitrateMbps && `${Math.round(item.bitrateMbps)} Mbit/s`,
    item.seeders !== null && `${item.seeders} seeders`,
    item.languages.map(languageName).join(", "),
  ];
  return list.filter((fact): fact is string => !!fact);
}

/** What a test of a source found, in words. */
export function statusName({ status, peers }: StreamItem): string {
  const name = STATUS[status];
  if (peers === null || status === "testing") return name;
  return `${name}, ${peers} ${peers === 1 ? "person has" : "people have"} it`;
}

const STATUS: Record<StreamItem["status"], string> = {
  notTested: "Not tested", testing: "Testing", fast: "Fast", slow: "Slow",
  noAnswer: "No answer yet", dead: "Does not work",
};

const RESOURCES: Record<string, string> = {
  catalog: "Lists of titles", meta: "Details", stream: "Sources", subtitles: "Subtitles",
  addon_catalog: "Lists of other addons",
};

/** These receive something instead of supplying it. */
const LISTENS: Record<string, string> = {
  player: "what you play", library: "what is in your library",
};

export const supplies = (resources: string[]) =>
  resources.filter((resource) => !(resource in LISTENS)).map(resourceName);

/** What an addon wants to be told, if anything. */
export const wantsToKnow = (resources: string[]) =>
  resources.flatMap((resource) => LISTENS[resource] ?? []).join(" and ");

export function resourceName(resource: string): string {
  return RESOURCES[resource] ?? resource;
}

export function warningText(warning: Warning): string {
  switch (warning) {
    case "adult": return "Contains adult content.";
    case "p2p": return "May use peer-to-peer sharing.";
    case "insecure":
      return "Not encrypted: others on the network can read what is sent.";
  }
}

/** Such as "1 hour 5 minutes left". */
export function timeLeft(ms: number): string {
  const minutes = Math.max(1, Math.ceil(ms / 60_000));
  const some = (count: number, unit: string) =>
    count ? `${count} ${unit}${count === 1 ? "" : "s"} ` : "";
  return `${some(Math.floor(minutes / 60), "hour")}${some(minutes % 60, "minute")}left`;
}

export function clock(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(seconds / 3600);
  const rest = `${Math.floor(seconds / 60) % 60}:${two(seconds % 60)}`;
  return hours ? `${hours}:${rest.padStart(5, "0")}` : rest;
}

/** In bytes per second. */
function speed(bps: number): string {
  return bps >= 1e6 ? `${(bps / 1e6).toFixed(1)} MB/s` : `${Math.round(bps / 1000)} kB/s`;
}

export function peersName({ peers, downloadBps }: TorrentActivity): string {
  if (!peers) return "Looking for peers";
  return `${peers} ${peers === 1 ? "peer" : "peers"}, ${speed(downloadBps)}`;
}

export function activityName(activity: TorrentActivity): string {
  if (!activity.peers) return peersName(activity);
  return `${peersName(activity)} down, ${speed(activity.uploadBps)} up`;
}
