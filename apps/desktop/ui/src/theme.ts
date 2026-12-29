import { palette } from "./palette.ts";

export type { Palette } from "./palette.ts";

/** For a computer that does not say its accent. */
const DEFAULT_ACCENT = "#7c5cff";
const system = matchMedia("(prefers-color-scheme: dark)");
let accent = DEFAULT_ACCENT;
let alwaysDark = false;
/** Instead of what Windows says. Only the preview on the website uses it. */
let chosen: boolean | null = null;

function apply() {
  const dark = alwaysDark || (chosen ?? system.matches);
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

export function setDark(on: boolean | null) {
  chosen = on;
  apply();
}

/** Next to a film, a light page would glare. */
export function keepDark(on: boolean) {
  if (alwaysDark === on) return;
  alwaysDark = on;
  apply();
}

system.addEventListener("change", apply);
