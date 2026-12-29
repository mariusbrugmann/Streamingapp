/**
 * The colours of the page, worked out from the accent colour of Windows. The rules are those of
 * AI Rewriter (its src/theme.rs), so that both apps look the same next to each other.
 */

type Rgb = [red: number, green: number, blue: number];

/** For a computer that does not say its accent. */
const DEFAULT_ACCENT = "#7c5cff";
const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];
const INK: Rgb = [20, 20, 26];
/** What text needs. */
const READABLE = 4.5;

export type Palette = Record<
  "ground" | "panel" | "raised" | "line" | "text" | "dim" | "accent" | "accent-hover"
  | "on-accent" | "band" | "on-band" | "good" | "bad", string
>;

const parse = (hex: string): Rgb =>
  [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16)) as Rgb;
const hex = (color: Rgb) =>
  `#${color.map((part) => part.toString(16).padStart(2, "0")).join("")}`;

const mix = (a: Rgb, b: Rgb, share: number) =>
  a.map((part, n) => Math.round(part + (b[n]! - part) * share)) as Rgb;

function luminance(color: Rgb): number {
  const [r, g, b] = color.map((part) => {
    const c = part / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as Rgb;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: Rgb, b: Rgb): number {
  const [dark, light] = [luminance(a), luminance(b)].sort((x, y) => x - y) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

function lightness(color: Rgb): number {
  return (Math.max(...color) + Math.min(...color)) / 510;
}

/** The same hue and saturation, lighter or darker. */
function withLightness(color: Rgb, wanted: number): Rgb {
  const most = Math.max(...color) / 255;
  const least = Math.min(...color) / 255;
  const l = (most + least) / 2;
  const range = most - least;
  const next = Math.min(1, Math.max(0, wanted));
  const saturation = range ? range / (1 - Math.abs(2 * l - 1)) : 0;
  const reach = saturation * (1 - Math.abs(2 * next - 1));
  return color.map((part) => {
    const place = range ? (part / 255 - least) / range : 0.5;
    return Math.round(Math.min(1, Math.max(0, next + (place - 0.5) * reach)) * 255);
  }) as Rgb;
}

/** Moves a colour in small steps until it is good enough, or cannot go further. */
function adjust(color: Rgb, step: number, enough: (color: Rgb) => boolean): Rgb {
  let now = color;
  for (let l = lightness(color) + step; !enough(now) && l >= 0 && l <= 1; l += step) {
    now = withLightness(color, l);
  }
  return now;
}

export function palette(accentHex: string, dark: boolean): Palette {
  const raw = parse(accentHex);
  const away = dark ? WHITE : BLACK;
  const step = dark ? 0.01 : -0.01;
  const ground = mix(dark ? [18, 18, 22] : [246, 246, 249], raw, dark ? 0.07 : 0.06);
  const panel = mix(ground, away, dark ? 0.07 : 0.05);
  const raised = mix(ground, away, dark ? 0.13 : 0.1);
  const label = (on: Rgb) => (contrast(on, WHITE) >= contrast(on, INK) ? WHITE : INK);
  const readable = (color: Rgb) =>
    adjust(color, step, (c) => [ground, panel, raised].every((on) => contrast(c, on) >= READABLE));

  // First so that it can be seen, and then so that a label on it can be read.
  const visible = adjust(raw, step * 1.5, (c) => contrast(c, ground) >= 3);
  // A large area is seen in any case, so there it stays as close to the real one as it can.
  const band = adjust(raw, label(raw) === WHITE ? -0.01 : 0.01,
    (c) => contrast(c, label(raw)) >= READABLE);
  const accent = adjust(visible, step, (c) => contrast(c, label(c)) >= READABLE);
  return {
    ground: hex(ground),
    panel: hex(panel),
    raised: hex(raised),
    line: hex(mix(ground, away, dark ? 0.36 : 0.42)),
    text: hex(dark ? [236, 236, 242] : [28, 28, 34]),
    dim: hex(readable(dark ? [150, 150, 166] : [98, 98, 112])),
    accent: hex(accent),
    "accent-hover": hex(
      withLightness(accent, lightness(accent) + (label(accent) === WHITE ? -0.05 : 0.05))),
    "on-accent": hex(label(accent)),
    band: hex(band),
    "on-band": hex(label(raw)),
    good: hex(readable(dark ? [110, 231, 160] : [16, 108, 50])),
    bad: hex(readable(dark ? [255, 138, 138] : [176, 28, 28])),
  };
}

const system = matchMedia("(prefers-color-scheme: dark)");
let accent = DEFAULT_ACCENT;
let alwaysDark = false;

function apply() {
  const dark = alwaysDark || system.matches;
  const { style } = document.documentElement;
  for (const [name, color] of Object.entries(palette(accent, dark))) {
    style.setProperty(`--${name}`, color);
  }
  style.colorScheme = dark ? "dark" : "light";
}

/** Uses this accent from now on. What is no colour changes nothing. */
export function setAccent(next: unknown) {
  if (typeof next === "string" && /^#[0-9a-f]{6}$/i.test(next)) accent = next;
  apply();
}

/** Next to a film, a light page would glare. */
export function keepDark(on: boolean) {
  if (alwaysDark === on) return;
  alwaysDark = on;
  apply();
}

system.addEventListener("change", apply);
