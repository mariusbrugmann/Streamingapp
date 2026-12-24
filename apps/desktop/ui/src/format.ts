import type { Quality, StreamItem, Warning } from "@app/client";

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

const RESOURCES: Record<string, string> = {
  catalog: "Lists of titles", meta: "Details", stream: "Sources", subtitles: "Subtitles",
  addon_catalog: "Lists of other addons",
};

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
