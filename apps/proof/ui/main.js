const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let paused = false;
let position = 0;
let duration = 0;
let dragging = false;
let openedAt = 0;
let opened = "";
let buffering = false;

const setStatus = (text) => ($("status").textContent = text);
const run = (command, args) => invoke(command, args).catch((e) => setStatus(`Error: ${e}`));
const sinceOpen = () => `${Math.round(performance.now() - openedAt)} ms`;

function clock(seconds) {
  const total = Math.floor(seconds);
  const minutes = Math.floor(total / 60) % 60;
  const rest = String(total % 60).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  return hours ? `${hours}:${String(minutes).padStart(2, "0")}:${rest}` : `${minutes}:${rest}`;
}

function showTime() {
  if (!dragging) $("seek").value = position;
  $("time").textContent = `${clock(position)} / ${clock(duration)}`;
}

listen("player", ({ payload: event }) => {
  switch (event.type) {
    case "opened":
      opened = sinceOpen();
      setStatus(`Opened ${opened}`);
      break;
    case "firstFrame":
      document.body.classList.remove("empty");
      setStatus(`Opened ${opened} · first frame ${sinceOpen()}`);
      break;
    case "position":
      position = event.seconds;
      showTime();
      break;
    case "duration":
      duration = event.seconds;
      $("seek").max = duration;
      showTime();
      break;
    case "paused":
      paused = event.paused;
      $("pause").textContent = paused ? "Play" : "Pause";
      break;
    case "buffering":
      if (event.buffering) setStatus("Buffering…");
      else if (buffering) setStatus("Playing");
      buffering = event.buffering;
      break;
    case "ended":
      document.body.classList.add("empty");
      setStatus("Ended");
      break;
    case "failed":
      document.body.classList.add("empty");
      setStatus(`Failed: ${event.message}`);
      break;
  }
});

function open() {
  openedAt = performance.now();
  setStatus("Opening…");
  run("set_paused", { paused: false });
  run("open", { address: $("address").value });
}

$("open").addEventListener("submit", (e) => {
  e.preventDefault();
  open();
});
run("initial_address").then((address) => {
  if (!address) return;
  $("address").value = address;
  open();
});
$("pause").addEventListener("click", () => run("set_paused", { paused: !paused }));
$("back").addEventListener("click", () => run("seek_to", { seconds: Math.max(0, position - 10) }));
$("forward").addEventListener("click", () => run("seek_to", { seconds: position + 10 }));
$("seek").addEventListener("input", () => (dragging = true));
$("seek").addEventListener("change", (e) => {
  dragging = false;
  run("seek_to", { seconds: Number(e.target.value) });
});
$("fullscreen").addEventListener("click", () => run("toggle_fullscreen"));
$("report").addEventListener("click", async () => {
  const text = await run("get_report");
  if (!text) return;
  const box = $("report-text");
  box.value = text;
  box.hidden = false;
  box.select();
  try {
    await navigator.clipboard.writeText(text);
    setStatus("Report copied. Press Esc to hide it.");
  } catch {
    setStatus("Press Ctrl+C to copy the report, then Esc to hide it.");
  }
});
addEventListener("keydown", (e) => {
  if (e.key === "Escape") $("report-text").hidden = true;
});
addEventListener("pointermove", (e) => {
  $("pointer").style.transform = `translate(${e.clientX + 14}px, ${e.clientY + 14}px)`;
});
