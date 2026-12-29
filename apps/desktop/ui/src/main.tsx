import { createRoot } from "react-dom/client";
import { createClient, type Command } from "@app/client";
import { App } from "./app.tsx";
import { ClientContext } from "./state.ts";
import { setAccent, setDark } from "./theme.ts";
import "./style.css";

// The window says it before the page loads, so that no other colour is seen first.
setAccent((window as { accentColour?: unknown }).accentColour);
const root = createRoot(document.getElementById("root")!);

if (import.meta.env.DEV || import.meta.env.MODE === "mock") {
  // Without the app around it, the interface talks to a pretend one.
  const { mockTransport, scenarios } = await import("@app/client/mock");
  const { ScenarioMenu, currentScenario } = await import("./ScenarioMenu.tsx");
  const name = currentScenario(scenarios);
  if (!location.hash) location.replace(`#${scenarios[name].route}`);
  const transport = mockTransport(name);
  // Lets tests see what the interface asked for.
  const sentCommands: Command[] = [];
  Object.assign(window, { sentCommands, setAccent, setDark });
  // On the website, which has its own buttons for this.
  const demo = new URLSearchParams(location.search).has("demo");
  if (demo) {
    const { pretendVideo, waitForFocus } = await import("./demo.ts");
    pretendVideo();
    waitForFocus();
  }
  const send = (command: Command) => {
    sentCommands.push(command);
    return transport.send(command);
  };
  root.render(
    <ClientContext value={createClient({ ...transport, send })}>
      <App extra={!demo && <ScenarioMenu scenarios={scenarios} name={name} />} />
    </ClientContext>,
  );
} else {
  const { onAccent, tauriTransport } = await import("@app/client/tauri");
  onAccent(setAccent);
  root.render(
    <ClientContext value={createClient(tauriTransport())}><App /></ClientContext>,
  );
}
