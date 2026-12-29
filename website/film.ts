/**
 * The film: a camera moves through real windows of the app. Everything on screen follows from the
 * time alone, so that it can be paused, looked at in any second, and written to a file.
 */
import { palette } from "../apps/desktop/ui/src/palette.ts";
import { film as lanterns } from "../packages/client/src/mock/art.ts";

export const SECONDS = 27;
/** Where the page begins, so that the picture it has before the film is the same. */
export const START = 1.3;
/** Shows best what the app does, for those who want no motion. */
export const STILL = 13.4;
const WIDE = 1920;
const HIGH = 1080;
/** The window, with its title bar. */
const W = 1280;
const BAR = 36;
/** The cut of the logo: how far it moves left on the way down, for each pixel. */
const SLANT = 12 / 64;

const LINK = "https://films.example/manifest.json";
const ACCENTS = ["#ca5010", "#e3008c", "#0078d4"];

const NAMES = ["empty", "dialog", "review", "filled", "title", "player", "trying", "home"] as const;
type Name = (typeof NAMES)[number];
type Point = [x: number, y: number];

// Time

const clamp = (value: number, from = 0, to = 1) => Math.min(to, Math.max(from, value));
/** How far something is that begins at `from` and takes `length`. */
const part = (t: number, from: number, length: number) => clamp((t - from) / length);
const soft = (x: number) => x < 0.5 ? 4 * x ** 3 : 1 - (2 - 2 * x) ** 3 / 2;
const landing = (x: number) => 1 - (1 - x) ** 4;
const leaving = (x: number) => x ** 3;
const mix = (a: number, b: number, share: number) => a + (b - a) * share;

/** `focus` of the window lies at `at` of the stage, `zoom` times as large. */
type View = { t: number; focus: Point; at: Point; zoom: number; move: number };

// Each says when the camera has arrived, and how long it moved before that.
const VIEWS: View[] = [
  { t: 0, focus: [640, 378], at: [1420, 1560], zoom: 1.2, move: 0 },
  { t: 1.1, focus: [640, 378], at: [1420, 640], zoom: 1.2, move: 1.1 },
  { t: 2.9, focus: [600, 300], at: [1440, 560], zoom: 1.42, move: 1.4 },
  { t: 3.9, focus: [640, 390], at: [1440, 560], zoom: 1.36, move: 0.8 },
  { t: 7.8, focus: [640, 378], at: [1080, 640], zoom: 1.24, move: 1.1 },
  { t: 10.7, focus: [420, 330], at: [1030, 600], zoom: 1.5, move: 1.2 },
  { t: 12, focus: [1052, 330], at: [1330, 520], zoom: 1.86, move: 1 },
  { t: 15.1, focus: [150, 500], at: [1290, 610], zoom: 1.9, move: 0.9 },
  { t: 16.6, focus: [640, 396], at: [960, 540], zoom: 1.5, move: 0.9 },
  { t: 21.9, focus: [640, 396], at: [960, 540], zoom: 1.6, move: 5 },
  { t: 23, focus: [640, 378], at: [1330, 600], zoom: 1.14, move: 1.1 },
  { t: 25, focus: [640, 378], at: [1340, 580], zoom: 1.18, move: 1.6 },
  { t: 25.8, focus: [640, 378], at: [1340, 1660], zoom: 1.18, move: 0.75 },
];

/** Which window is seen, and how long the slanted cut to it takes. */
const CUTS: { t: number; name: Name; length: number }[] = [
  { t: 0, name: "empty", length: 0 },
  { t: 3.3, name: "dialog", length: 0 },
  { t: 5.7, name: "review", length: 0 },
  { t: 6.75, name: "filled", length: 0.7 },
  { t: 11.15, name: "title", length: 0.7 },
  { t: 15.65, name: "player", length: 0.8 },
  { t: 18.7, name: "trying", length: 0.5 },
  { t: 20.2, name: "player", length: 0.7 },
  { t: 22.1, name: "home", length: 0.8 },
];

type Caption = {
  from: number; to: number; text: string; at: Point; size: number;
  /** Behind the words, where the window would be. */
  slab?: number;
  /** The window's own words are on the left then. */
  right?: true;
};
const CAPTIONS: Caption[] = [
  { from: 0.5, to: 3.4, text: "Nothing\nin it yet", at: [96, 330], size: 128 },
  { from: 3.7, to: 6.7, text: "You add\nan addon", at: [96, 330], size: 108 },
  { from: 7.3, to: 9.4, text: "and it fills up", at: [96, 48], size: 104 },
  { from: 11.7, to: 14.6, text: "It tests\nthe sources", at: [96, 300], size: 112, slab: 710 },
  { from: 14.85, to: 16, text: "Press\nPlay", at: [96, 330], size: 160, slab: 790 },
  { from: 18.55, to: 20.1, text: "A source\nfails", at: [1290, 330], size: 128, slab: 1160, right: true },
  { from: 20.45, to: 22.2, text: "The next one\ntakes over", at: [96, 330], size: 108, slab: 830 },
  { from: 22.7, to: 25.3, text: "In your\nWindows\ncolour", at: [96, 280], size: 108 },
];

/** Where the pointer goes: an element of a window, or a place in it. */
const POINTER: { t: number; to: Point | [Name, string]; click?: true }[] = [
  { t: 1.6, to: [1000, 640] },
  { t: 3.05, to: ["empty", ".primary"], click: true },
  { t: 4, to: [760, 420] },
  { t: 5.45, to: ["dialog", "dialog .primary"], click: true },
  { t: 6.55, to: ["review", "dialog .primary"], click: true },
  { t: 9.6, to: [900, 690] },
  { t: 10.95, to: ["filled", ".poster"], click: true },
  { t: 12.2, to: [760, 700] },
  { t: 15.4, to: ["title", ".play .primary"], click: true },
  { t: 16.6, to: [1500, 900] },
];

/** When a source says something else than in the window that was taken. */
const TESTS = [
  { row: 0, tested: 13.5 }, { row: 1, tested: 12.9 }, { row: 2, tested: 13.9 },
];

function view(t: number): Omit<View, "t" | "move"> {
  let now = VIEWS[0]!;
  let result = { focus: now.focus, at: now.at, zoom: now.zoom };
  for (const next of VIEWS.slice(1)) {
    const share = soft(part(t, next.t - next.move, next.move));
    if (share === 0) break;
    const between = (a: Point, b: Point): Point => [mix(a[0], b[0], share), mix(a[1], b[1], share)];
    result = {
      focus: between(result.focus, next.focus), at: between(result.at, next.at),
      // So that it seems to move evenly, however close it is.
      zoom: Math.exp(mix(Math.log(result.zoom), Math.log(next.zoom), share)),
    };
    now = next;
  }
  return result;
}

const rgb = (hex: string) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
const between = (a: string, b: string, share: number) => {
  const to = rgb(b);
  return `#${rgb(a).map((v, n) => Math.round(mix(v, to[n]!, share)).toString(16).padStart(2, "0")).join("")}`;
};

/** Everything left of a slanted edge that crosses the middle at `x`. */
const leftOf = (x: number, high: number) => {
  const lean = high * SLANT / 2;
  return `polygon(-50% 0, ${x + lean}px 0, ${x - lean}px ${high}px, -50% 100%)`;
};

const rightOf = (x: number, high: number) => {
  const lean = high * SLANT / 2;
  return `polygon(150% 0, ${x + lean}px 0, ${x - lean}px ${high}px, 150% 100%)`;
};

const LOGO_BACK = "M6.5 8.5A4 4 0 0 1 12.37 4.96L23.93 11.06L15.21 57.54L12.37 59.04A4 4 0 0 1 6.5 55.5z";
const LOGO_FRONT = "M27.11 12.74L56.87 28.46A4 4 0 0 1 56.87 35.54L19.1 55.49z";

const TEMPLATE = `
  <div class="film-stage">
    <div class="film-planes"><i></i><i></i><i></i></div>
    <div class="film-window">
      <div class="film-title"><svg viewBox="0 0 64 64"><path class="behind" d="${LOGO_BACK}"/><path class="front" d="${LOGO_FRONT}"/></svg>
        <span>Streamingapp</span><svg class="film-buttons" viewBox="0 0 138 36"><path d="M18 18.500h10M64.500 13.500h9v9h-9zM110 13l10 10m0-10l-10 10"/></svg></div>
      <div class="film-panes"></div>
      <svg class="film-pointer" viewBox="0 0 24 24"><path d="M5 2.500v17l4.300-4 2.700 6.200 2.700-1.200-2.700-6h5.800z"/></svg>
    </div>
    <div class="film-slab"></div><div class="film-slab"></div>
    <div class="film-captions"></div>
    <div class="film-end"><svg viewBox="0 0 64 64"><path class="behind" d="${LOGO_BACK}"/><path class="front" d="${LOGO_FRONT}"/></svg><span>Streamingapp</span></div>
  </div>`;

export type Film = {
  /** Shows this second. */
  seek: (t: number) => void;
  play: () => void;
  pause: () => void;
  readonly playing: boolean;
  setAccent: (accent: string) => void;
};

/** Fills `host`, which has the form 16 to 9. Resolves once every window is there. */
export async function mount(
  host: HTMLElement, base: string, startAccent: string,
  /** Hears the colours of every moment. */
  onColours?: (colours: Record<string, string>) => void,
): Promise<Film> {
  host.innerHTML = TEMPLATE;
  // Its windows are real pages, but nobody is meant to use them.
  host.inert = true;
  const find = <T extends Element = HTMLElement>(what: string) => host.querySelector<T>(what)!;
  const [stage, win, panesBox, end, pointer] = [
    ".film-stage", ".film-window", ".film-panes", ".film-end", ".film-pointer",
  ].map((what) => find(what)) as [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement];
  const slabs = [...host.querySelectorAll<HTMLElement>(".film-slab")];
  const planes = [...host.querySelectorAll<HTMLElement>(".film-planes i")];

  // The picture that plays. Its own clock is stopped, and set by hand.
  const picture = document.createElement("div");
  picture.className = "film-picture";
  picture.innerHTML = decodeURIComponent(lanterns(true).split(",").slice(1).join(","));
  const moving = picture.querySelector("svg")!;
  moving.pauseAnimations();

  const panes = {} as Record<Name, { box: HTMLElement; page: Document }>;
  await Promise.all(NAMES.map(async (name) => {
    const box = document.createElement("div");
    box.className = "film-pane";
    if (name === "player") box.append(picture);
    const frame = document.createElement("iframe");
    frame.tabIndex = -1;
    frame.title = "";
    frame.src = `${base}windows/${name}.html`;
    const loaded = new Promise((done) => frame.addEventListener("load", done, { once: true }));
    box.append(frame);
    panesBox.append(box);
    await loaded;
    panes[name] = { box, page: frame.contentDocument! };
    const style = panes[name].page.createElement("style");
    style.textContent = `html { scrollbar-width: none; overflow: hidden }
      dialog { position: fixed; inset: 0; margin: auto; box-shadow: 0 0 0 99rem rgb(0 0 0 / .6) }
      textarea { resize: none }`;
    panes[name].page.head.append(style);
  }));

  const words = CAPTIONS.map((caption) => {
    const box = document.createElement("p");
    box.style.cssText = `left:${caption.at[0]}px;top:${caption.at[1]}px;font-size:${caption.size}px`;
    for (const line of caption.text.split("\n")) {
      const row = document.createElement("span");
      for (const word of line.split(" ")) {
        const holder = document.createElement("b");
        const inner = document.createElement("i");
        inner.textContent = word;
        holder.append(inner);
        row.append(holder);
      }
      box.append(row);
    }
    find(".film-captions").append(box);
    return { caption, box, inner: [...box.querySelectorAll("i")] };
  });

  const input = panes.dialog.page.querySelector("textarea")!;
  const posters = [...panes.filled.page.querySelectorAll<HTMLElement>(".row")]
    .flatMap((row, y) => [...row.querySelectorAll<HTMLElement>(".poster")].map((poster, x) => ({ poster, x, y })));
  const filledMain = panes.filled.page.querySelector<HTMLElement>("main")!;
  const sources = [...panes.title.page.querySelectorAll<HTMLElement>(".source")].map((row) => {
    const status = row.querySelector<HTMLElement>(".why span")!;
    return { row, status, text: status.textContent, look: status.className };
  });
  const time = panes.player.page.querySelector<HTMLElement>(".scrubber span")!;
  const played = panes.player.page.querySelector<HTMLElement>(".played")!;
  const handle = panes.player.page.querySelector<HTMLElement>(".handle")!;

  function place(to: Point | [Name, string]): Point {
    if (typeof to[0] === "number") return to as Point;
    const box = panes[to[0]].page.querySelector(to[1] as string)!.getBoundingClientRect();
    return [box.left + Math.min(box.width * 0.6, 120), BAR + box.top + Math.min(box.height * 0.6, 150)];
  }
  const stops = POINTER.map(({ t, to, click }) => ({ t, at: place(to), click }));

  let accent = startAccent;
  let painted = "";
  function paint(colour: string) {
    if (colour === painted) return;
    painted = colour;
    const dark = palette(colour, true);
    onColours?.(dark);
    const roots = [stage, ...NAMES.map((name) => panes[name].page.documentElement)];
    for (const root of roots) {
      for (const [name, value] of Object.entries(dark)) root.style.setProperty(`--${name}`, value);
    }
    stage.style.setProperty("--away", dark["on-band"] === "#ffffff" ? "#000" : "#fff");
    for (const root of roots.slice(1)) root.style.colorScheme = "dark";
  }

  let now = 0;
  function render(t: number) {
    now = t;
    // Colours

    const seconds = [22.9, 23.6, 24.3];
    let colour = accent;
    seconds.forEach((at, n) => { colour = between(colour, ACCENTS[n]!, soft(part(t, at, 0.35))); });
    paint(between(colour, accent, soft(part(t, 25.5, 0.5))));

    // The ground is never still.
    planes.forEach((plane, n) => {
      const x = [180, 940, 1500][n]! + Math.sin(t * 2 * Math.PI / SECONDS + n * 2.1) * [150, 210, 120][n]!;
      plane.style.transform = `translateX(${x}px) skewX(${-Math.atan(SLANT)}rad)`;
    });

    // Camera

    const { focus, at, zoom } = view(t);
    const breath = Math.sin(t * 0.9) * 5;
    win.style.transform = `translate(${at[0] - focus[0] * zoom}px, ${at[1] - focus[1] * zoom + breath}px) scale(${zoom})`;
    const full = soft(part(t, 15.9, 0.7)) * (1 - soft(part(t, 21.9, 0.7)));
    win.style.borderRadius = `${10 * (1 - full)}px`;

    // Windows, each cut over the one before it

    const reached = CUTS.filter((cut) => t >= cut.t);
    const cut = reached.at(-1)!;
    const before = reached.at(-2);
    const share = cut.length ? soft(part(t, cut.t, cut.length)) : 1;
    for (const name of NAMES) {
      const { box } = panes[name];
      const top = name === cut.name;
      const seen = top || (share < 1 && name === before?.name);
      box.style.visibility = seen ? "visible" : "hidden";
      box.style.zIndex = top ? "1" : "0";
      box.style.clipPath = top && share < 1 ? leftOf(mix(-90, W + 90, share), 720) : "none";
    }

    // The link is written.
    input.value = LINK.slice(0, Math.round(LINK.length * part(t, 4, 1.1)));

    // The first films arrive.
    for (const { poster, x, y } of posters) {
      const arrived = landing(part(t, 7 + x * 0.09 + y * 0.28, 0.85));
      poster.style.transform = `translateX(${(1 - arrived) * 620}px) rotate(${(1 - arrived) * 7}deg)`;
      poster.style.opacity = `${Math.min(1, arrived * 1.6)}`;
    }
    filledMain.scrollTop = Math.round(210 * soft(part(t, 8.6, 1)) * (1 - soft(part(t, 9.7, 0.8))));

    // Sources

    sources.forEach(({ row, status, text, look }, n) => {
      const arrived = landing(part(t, 11.45 + n * 0.1, 0.5));
      row.style.transform = `translateX(${(1 - arrived) * 420}px)`;
      const test = TESTS.find((one) => one.row === n);
      const begins = 12.15 + n * 0.12;
      const tested = !test || t >= test.tested;
      status.textContent = tested ? text : t < begins ? "Not tested" : "Testing";
      status.className = tested ? look : "";
      // What was just found out stands out for a moment.
      const glow = test ? 1 - part(t, test.tested, 0.8) : 0;
      row.style.boxShadow = test && t >= test.tested && glow > 0
        ? `0 0 0 ${2.5 * glow}px var(--accent)` : "";
    });

    // The film in the film

    const lost = part(t, 18.1, 0.15) && t < 20.2;
    const runs = t < 18.1 ? t : t < 20.2 ? 18.1 : t - 2.1;
    moving.setCurrentTime(runs * 2.6);
    picture.style.filter = lost ? `saturate(${1 - part(t, 18.1, 0.35)}) brightness(${1 - 0.35 * part(t, 18.1, 0.35)})` : "";
    const position = 754 + Math.floor(runs - 15);
    time.textContent = `${Math.floor(position / 60)}:${String(position % 60).padStart(2, "0")}`;
    played.style.width = handle.style.left = `${position / 67.2}%`;

    // Pointer

    let point = stops[0]!.at;
    let pressed = 0;
    for (const [n, stop] of stops.entries()) {
      const from = stops[n - 1]?.t ?? 0;
      const length = Math.min(0.9, stop.t - from - 0.15);
      const moved = soft(part(t, stop.t - length, length));
      point = [mix(point[0], stop.at[0], moved), mix(point[1], stop.at[1], moved)];
      if (stop.click) pressed = Math.max(pressed, 1 - Math.abs(t - stop.t - 0.12) / 0.12);
    }
    const seen = part(t, 0.9, 0.3) * (1 - part(t, 15.7, 0.3));
    pointer.style.opacity = `${seen}`;
    pointer.style.transform =
      `translate(${point[0]}px, ${point[1]}px) scale(${(2.1 - 0.4 * Math.max(0, pressed)) / zoom})`;

    // Words

    const edges = [-200, WIDE + 200];
    for (const { caption, box, inner } of words) {
      const shown = t >= caption.from - 0.2 && t < caption.to + 0.45;
      box.style.visibility = shown ? "visible" : "hidden";
      if (caption.slab) {
        const open = landing(part(t, caption.from - 0.35, 0.6)) - leaving(part(t, caption.to, 0.4));
        if (open > 0) edges[caption.right ? 1 : 0] = mix(caption.right ? WIDE + 200 : -200, caption.slab, open);
      }
      if (!shown) continue;
      inner.forEach((word, n) => {
        const rise = 1 - landing(part(t, caption.from + n * 0.08, 0.6));
        const go = leaving(part(t, caption.to + n * 0.03, 0.32));
        word.style.transform = `translateY(${rise * 112 - go * 112}%) skewX(${(rise - go) * -10}deg)`;
      });
    }
    slabs.forEach((slab, n) => {
      const edge = edges[n]!;
      slab.style.clipPath = n ? rightOf(edge, HIGH) : leftOf(edge, HIGH);
      slab.style.visibility = edge > -150 && edge < WIDE + 150 ? "visible" : "hidden";
    });

    // The end: both parts of the logo meet.

    const [back, front] = end.querySelectorAll("path");
    const meets = landing(part(t, 25.45, 0.7));
    const ends = leaving(part(t, 26.6, 0.4));
    end.style.visibility = t > 25.45 ? "visible" : "hidden";
    end.style.opacity = `${Math.min(1, meets * 2) * (1 - ends)}`;
    back!.style.transform = `translateX(${(1 - meets) * -60}px)`;
    front!.style.transform = `translateX(${(1 - landing(part(t, 25.55, 0.8))) * 90}px)`;
    const name = end.querySelector("span")!;
    name.style.clipPath = `inset(-20% ${(1 - soft(part(t, 25.75, 0.6))) * 100}% -20% 0)`;
  }

  const fit = () => { stage.style.transform = `scale(${host.clientWidth / WIDE})`; };
  new ResizeObserver(fit).observe(host);
  fit();

  let wanted = false;
  let last = 0;
  let request = 0;
  const step = (stamp: number) => {
    if (last) render((now + Math.min(0.1, (stamp - last) / 1000)) % SECONDS);
    last = stamp;
    request = requestAnimationFrame(step);
  };
  render(START);
  return {
    seek: render,
    play() {
      if (wanted) return;
      wanted = true;
      last = 0;
      request = requestAnimationFrame(step);
    },
    pause() {
      wanted = false;
      cancelAnimationFrame(request);
    },
    get playing() { return wanted; },
    setAccent(next) {
      accent = next;
      render(now);
    },
  };
}
