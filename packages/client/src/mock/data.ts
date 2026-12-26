import type {
  AddonItem, CatalogInfo, Meta, MetaPreview, Notice, PosterShape, StreamItem, Video,
} from "../generated/api.ts";

/** Invented titles only. */
const NAMES = [
  "The Quiet Harbour", "Paper Lanterns", "Nine Winters", "Glass Orchard", "The Cartographer",
  "Salt and Signal", "Low Tide Radio", "A Field of Clocks", "Northbound", "The Last Greenhouse",
  "Copper Rain", "Small Hours", "Tin Horizon", "The Understudy", "Moth Season", "Far Ferry",
  "Every Other Tuesday", "Hollow Pines", "The Lighthouse Exam", "Second Snow", "Marble Street",
  "Slow Comet", "The Borrowed House", "Kite Weather",
];

const SIZES: Record<PosterShape, [number, number]> = {
  poster: [270, 400], square: [300, 300], landscape: [480, 270],
};

/** A picture that needs no network. */
export function art(name: string, number: number, [width, height]: [number, number]): string {
  const hue = (number * 47) % 360;
  const x = 20 + ((number * 31) % 60);
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}">` +
    `<rect width="100%" height="100%" fill="hsl(${hue} 35% 26%)"/>` +
    `<circle cx="${x}%" cy="35%" r="${width / 4}" fill="hsl(${hue + 40} 55% 58%)"/>` +
    `<path d="M0 ${height * 0.75} L${width * 0.4} ${height * 0.5} L${width} ${height * 0.8}` +
    ` V${height} H0Z" fill="hsl(${hue} 40% 14%)"/>` +
    `<title>${name}</title></svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

export function title(number: number, shape: PosterShape = "poster"): MetaPreview {
  const index = number % NAMES.length;
  const round = Math.floor(number / NAMES.length);
  const name = NAMES[index] + (round ? ` ${round + 1}` : "");
  return {
    id: `m${number}`,
    kind: "movie",
    name,
    poster: art(name, number, SIZES[shape]),
    otherPoster: null,
    posterShape: shape,
    releaseInfo: String(1984 + ((number * 7) % 42)),
    imdbRating: (5.1 + ((number * 13) % 40) / 10).toFixed(1),
    genres: [["Drama", "Mystery"], ["Comedy"], ["Adventure", "Family"]][number % 3] ?? [],
    description: "A keeper of small secrets has one night to decide which of them to give away.",
  };
}

export function titles(from: number, count: number, shape?: PosterShape): MetaPreview[] {
  return Array.from({ length: count }, (_, n) => title(from + n, shape));
}

export function series(number: number): MetaPreview {
  return { ...title(number), id: `s${number}`, kind: "series" };
}

/** What the app has read of the lists. */
export const ALL_TITLES: MetaPreview[] = [
  ...titles(0, 60), ...Array.from({ length: 12 }, (_, n) => series(60 + n)),
];

function episode(season: number, number: number, released: string | null): Video {
  const name = `${["Arrivals", "The Long Table", "Weather Permitting", "Undertow"][number % 4]}`;
  return {
    id: `e${season}-${number}`, title: name, season, episode: number, released,
    thumbnail: art(name, season * 10 + number, [320, 180]),
    overview: "Someone comes back. Someone else has already left.",
  };
}

export const EPISODES: Video[] = [
  ...Array.from({ length: 8 }, (_, n) => episode(1, n + 1, `2021-03-${10 + n}T00:00:00.000Z`)),
  ...Array.from({ length: 5 }, (_, n) => episode(2, n + 1, `2023-05-${10 + n}T00:00:00.000Z`)),
  episode(2, 6, "2999-06-18T00:00:00.000Z"),
  episode(2, 7, null),
  { ...episode(0, 1, "2021-12-24T00:00:00.000Z"), title: "Behind the scenes" },
];

export function details(preview: MetaPreview): Meta {
  return {
    ...preview,
    background: art(preview.name, Number(preview.id.slice(1)) || 5, [1280, 720]),
    logo: null,
    runtime: "1h 52min",
    cast: ["Ada Winterbourne", "Tomas Reyk", "Ines Calloway"],
    directors: ["Petra Lind"],
    country: "Iceland",
    language: "English",
    awards: null,
    links: [],
    trailers: [],
    videos: preview.kind === "series" ? EPISODES : [],
    defaultVideoId: null,
    sourceAddonId: "details",
    fromList: false,
    incomplete: false,
  };
}

/** All that is known when no addon describes a title. */
export function fromList(preview: MetaPreview): Meta {
  return {
    ...details(preview), background: null, runtime: null, cast: [], directors: [], country: null,
    language: null, videos: [], fromList: true,
  };
}

export function addon(installId: string, name: string, change: Partial<AddonItem> = {}): AddonItem {
  return {
    installId, name, version: "1.4.0",
    description: `${name}, made up for trying out the interface.`,
    logo: null, displayUrl: `https://${installId}.example/…/manifest.json`,
    resources: ["stream"], types: ["movie", "series"], enabled: true, tier: "primary", order: 1,
    pinnedForMeta: false, configurable: false, warnings: [], health: "ok", timeoutMs: 3000,
    allowProbe: true, sharePlayback: false, shareLibrary: false, lists: [], ...change,
  };
}

export const ADDONS: AddonItem[] = [
  addon("details", "Test Library", {
    resources: ["catalog", "meta"], order: 1, pinnedForMeta: true,
  }),
  addon("quick", "Quick Links", { order: 2, configurable: true }),
  addon("slow", "Slow Links", {
    order: 3, tier: "backup", timeoutMs: 5000, warnings: ["p2p", "insecure"],
    displayUrl: "http://192.168.1.20/…/manifest.json",
  }),
];

export function catalog(id: string, name: string, change: Partial<CatalogInfo> = {}): CatalogInfo {
  return {
    installId: "details", addonName: "Test Library", name, kind: "movie", id,
    genres: ["Drama", "Comedy", "Mystery"], needsGenre: false, canSkip: true, ...change,
  };
}

export const CATALOGS: CatalogInfo[] = [
  catalog("popular", "Popular"),
  catalog("new", "New", { genres: [] }),
  catalog("shows", "Popular", { kind: "series" }),
  catalog("wide", "Festival picks", { needsGenre: true }),
];

let streams = 0;

export function stream(name: string, change: Partial<StreamItem> = {}): StreamItem {
  const lines = Number(/(\d{3,4})p/.exec(name)?.[1]) || null;
  const quality = lines === 2160 ? "4K" : lines ? `${lines}p` : "Unknown quality";
  return {
    streamId: `stream-${++streams}`, addonNames: ["Quick Links"], kind: "direct", name,
    description: "WEB-DL · English\n5.1 · subtitles inside", filename: null, resolution: lines,
    hdr: null, videoCodec: "HEVC", audio: "E-AC3", languages: ["eng"],
    sizeBytes: (lines ?? 700) * 4_200_000, bitrateMbps: (lines ?? 700) / 200, seeders: null,
    labelledCached: null, status: "notTested", peers: null, firstPieceMs: null,
    reasons: [quality], hiddenBy: null,
    unsupportedReason: null, youtubeId: null, destination: null, ...change,
  };
}

export const SOURCES: Record<
  "quick" | "slow" | "torrents" | "status" | "unplayable" | "youtube" | "links", () => StreamItem[]
> = {
  quick: () => [
    stream("1080p", { status: "fast", labelledCached: true }),
    stream("2160p HDR", { hdr: "HDR10", reasons: ["4K", "Too heavy for this connection"] }),
    stream("720p"),
  ],
  slow: () => [
    stream("1080p dead", {
      addonNames: ["Slow Links"], status: "dead",
    }),
    stream("480p", { addonNames: ["Slow Links"], videoCodec: "H.264" }),
    stream("2160p", {
      addonNames: ["Slow Links"], kind: "torrent", seeders: 48,
    }),
  ],
  torrents: () => [
    stream("1080p", { kind: "torrent", seeders: 120, reasons: ["1080p", "Many seeders"] }),
    stream("720p", { kind: "torrent", seeders: 3 }),
  ],
  status: () => [
    stream("1080p A", { status: "fast" }),
    stream("1080p B", {
      kind: "torrent", seeders: 40, status: "fast", peers: 12, firstPieceMs: 900,
    }),
    stream("1080p C", { kind: "torrent", status: "slow", peers: 1, firstPieceMs: 3100 }),
    stream("1080p D", { status: "testing" }),
    stream("720p"),
    stream("1080p E", { kind: "torrent", status: "noAnswer", peers: 0 }),
    stream("1080p F", { status: "dead" }),
  ],
  unplayable: () => [
    stream("1080p", { kind: "unsupported", unsupportedReason: "Usenet sources are not supported." }),
  ],
  youtube: () => [
    stream("On YouTube", {
      kind: "youtube", youtubeId: "aaaaaaaaaaa", description: null, videoCodec: null, audio: null,
      languages: [], sizeBytes: null, bitrateMbps: null, reasons: ["Unknown quality"],
    }),
  ],
  links: () => [
    ...SOURCES.quick(),
    ...SOURCES.youtube(),
    stream("Shop", {
      kind: "external", destination: "shop.example", description: "Rent it for a day",
      videoCodec: null, audio: null, languages: [], sizeBytes: null, bitrateMbps: null,
      reasons: ["Unknown quality"],
    }),
  ],
};

export const notices: Notice[] = ["Alder", "Birch", "Cedar"].map((name, index) => ({
  name,
  version: `${index + 1}.0`,
  licence: "MIT",
  address: `https://${name.toLowerCase()}.example`,
  text: `Copyright the authors of ${name}\n\n${"Permission is granted to anyone. ".repeat(40)}`,
}));
