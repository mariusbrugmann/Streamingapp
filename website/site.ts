import { palette } from "../apps/desktop/ui/src/palette.ts";
import { film as lanterns } from "../packages/client/src/mock/art.ts";
import { mount, STILL, type Film } from "./film.ts";

const find = <T extends HTMLElement>(what: string) => document.querySelector<T>(what)!;
const all = <T extends HTMLElement>(what: string) => [...document.querySelectorAll<T>(what)];
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const night = matchMedia("(prefers-color-scheme: dark)");
const root = document.documentElement;

// Colours

let accent = "#038387";
/** Until someone chooses, the system does. */
let dark: boolean | null = null;
let film: Film | undefined;

type AppWindow = { setAccent?: (accent: string) => void; setDark?: (dark: boolean) => void };
const app = find<HTMLIFrameElement>("#app");

function paint() {
  const isDark = dark ?? night.matches;
  for (const [name, colour] of Object.entries(palette(accent, isDark))) {
    root.style.setProperty(`--${name}`, colour);
  }
  root.style.colorScheme = isDark ? "dark" : "light";
  find<HTMLMetaElement>('meta[name="theme-color"]').content = palette(accent, isDark).band;
  for (const button of all("[data-dark]")) {
    button.setAttribute("aria-pressed", `${button.dataset["dark"] === `${isDark}`}`);
  }
  const inside = app.contentWindow as AppWindow | null;
  inside?.setAccent?.(accent);
  inside?.setDark?.(isDark);
  film?.setAccent(accent);
}
night.addEventListener("change", paint);
paint();

for (const button of all("[data-dark]")) {
  button.addEventListener("click", () => {
    dark = button.dataset["dark"] === "true";
    paint();
  });
}
for (const input of all<HTMLInputElement>('[name="accent"]')) {
  input.addEventListener("change", () => {
    accent = input.value;
    paint();
  });
}
find("#own").addEventListener("input", (event) => {
  accent = (event.target as HTMLInputElement).value;
  for (const input of all<HTMLInputElement>('[name="accent"]')) input.checked = false;
  paint();
});

// The interface inside the page

const HINTS: Record<string, string> = {
  "demo-empty": find("#hint").textContent!,
  demo: "Open a film, look into the library, or type in the search field.",
  "demo-title": "Press Play. The first source is dead, so the app goes on with the second.",
};
function open(scene: string) {
  const [scenario, route] = scene.split("#") as [string, string];
  app.src = `app/?demo&scenario=${scenario}#${route}`;
  find("#hint").textContent = HINTS[scenario]!;
}
/** The app sets its functions while it starts, which is after the frame says that it has loaded. */
app.addEventListener("load", function wait() {
  if ((app.contentWindow as AppWindow | null)?.setDark) paint();
  else if (app.src) setTimeout(wait, 50);
});
const scenes = all("[data-scene]");
for (const button of scenes) {
  button.addEventListener("click", () => {
    for (const other of scenes) other.setAttribute("aria-pressed", `${other === button}`);
    open(button.dataset["scene"]!);
  });
}
open(scenes[0]!.dataset["scene"]!);

/** The app needs 960 pixels, so on a smaller screen all of it gets smaller. */
new ResizeObserver(([entry]) => {
  const width = entry!.contentRect.width;
  const inner = Math.max(1080, Math.min(1280, width));
  app.style.width = `${inner}px`;
  app.style.height = `${inner * 9 / 16}px`;
  app.style.transform = `scale(${width / inner})`;
}).observe(find(".screen"));

// A source fails

const SOURCES = ["1080p from Example Films", "1080p from Example Backup", "720p from Example Films", "480p from Example Backup"];
const chain = find("#chain");
const says = find("#chain-says");
const breaker = find<HTMLButtonElement>("#break");
const picture = find(".picture");
find("#picture").innerHTML = decodeURIComponent(lanterns(!calm.matches).split(",").slice(1).join(","));
const drawing = picture.querySelector("svg")!;
const items = SOURCES.map((name) => {
  const item = document.createElement("li");
  item.append(...[name, ""].map((text) => Object.assign(document.createElement("span"), { textContent: text })));
  chain.append(item);
  return item;
});
let playing = 0;
let second = 41 * 60 + 7;

function tell(item: HTMLElement, state: "playing" | "failed" | "waiting") {
  item.dataset["state"] = state;
  item.lastElementChild!.textContent = { playing: "Playing", failed: "Failed", waiting: "Waiting" }[state];
}
function begin() {
  playing = 0;
  items.forEach((item, n) => tell(item, n ? "waiting" : "playing"));
  says.textContent = "The best source plays. The others wait.";
  breaker.textContent = "Make this source fail";
  picture.classList.remove("lost");
  drawing.unpauseAnimations();
}
breaker.addEventListener("click", () => {
  if (playing === items.length) return begin();
  if (picture.classList.contains("lost")) return;
  tell(items[playing]!, "failed");
  playing++;
  picture.classList.add("lost");
  picture.classList.remove("next");
  drawing.pauseAnimations();
  const next = items[playing];
  if (!next) {
    says.textContent = "Every source has failed. The app now says so, and offers to try again.";
    breaker.textContent = "Start again";
    return;
  }
  says.textContent = "Trying another source.";
  setTimeout(() => {
    tell(next, "playing");
    says.textContent = "The next source goes on in the same place.";
    picture.classList.add("next");
    picture.classList.remove("lost");
    drawing.unpauseAnimations();
  }, calm.matches ? 0 : 900);
});
begin();
setInterval(() => {
  if (picture.classList.contains("lost") || calm.matches) return;
  second++;
  const two = (value: number) => String(value).padStart(2, "0");
  find("#picture-time").textContent = `0:${two(Math.floor(second / 60) % 60)}:${two(second % 60)}`;
}, 1000);

// The film. It only runs while someone can see it, and stays stopped once someone stopped it.

const button = find<HTMLButtonElement>("#film-button");
const place = find(".film");
const opening = find(".opening");
let wanted = !calm.matches;
let seen = true;

function follow() {
  if (!film) return;
  if (wanted && seen && !document.hidden) film.play();
  else film.pause();
  button.textContent = wanted ? "Pause the film" : "Play the film";
}
button.addEventListener("click", () => {
  wanted = !wanted;
  follow();
});
document.addEventListener("visibilitychange", follow);
new IntersectionObserver(([entry]) => {
  seen = entry!.isIntersecting;
  follow();
}).observe(place);

// Built beside the picture that is there already, so that nothing flickers.
const stage = document.createElement("div");
stage.className = "film";
stage.style.cssText = "position:absolute;inset:0 0 auto;visibility:hidden";
place.before(stage);
await document.fonts.load('600 100px "Familjen Grotesk"');
film = await mount(stage, "./", accent, (colours) => {
  opening.style.setProperty("--film-band", colours["band"]!);
  opening.style.setProperty("--film-on-band", colours["on-band"]!);
});
film.setAccent(accent);
if (!wanted) film.seek(STILL);
stage.setAttribute("aria-hidden", "true");
stage.style.visibility = "";
button.hidden = false;
follow();
