import { mount, SECONDS } from "./film.ts";

const asked = new URLSearchParams(location.search);
const film = await mount(document.querySelector<HTMLElement>(".film")!, "./",
  `#${asked.get("accent") ?? "038387"}`);
await document.fonts.load('600 100px "Familjen Grotesk"');
Object.assign(window, { film, SECONDS });

if (asked.has("debug")) {
  const slider = Object.assign(document.createElement("input"), {
    type: "range", min: "0", max: `${SECONDS}`, step: "0.02", value: "0",
  });
  slider.style.cssText = "position:fixed;inset:auto 0 0;width:100%;margin:0";
  slider.addEventListener("input", () => film.seek(Number(slider.value)));
  document.body.append(slider);
} else if (!asked.has("clean")) film.play();

addEventListener("keydown", (event) => {
  if (event.key === "r") film.seek(0);
  if (event.key !== " ") return;
  event.preventDefault();
  if (film.playing) film.pause();
  else film.play();
});
