import { createRoot } from "react-dom/client";
import { createClient } from "@app/client";
import { App } from "./app.tsx";
import { ClientContext } from "./state.ts";
import "./style.css";

const root = createRoot(document.getElementById("root")!);

if (import.meta.env.DEV || import.meta.env.MODE === "mock") {
  // Without the app around it, the interface talks to a pretend one.
  const { mockTransport, scenarios } = await import("@app/client/mock");
  const { ScenarioMenu, currentScenario } = await import("./ScenarioMenu.tsx");
  const name = currentScenario(scenarios);
  if (!location.hash) location.replace(`#${scenarios[name].route}`);
  root.render(
    <ClientContext value={createClient(mockTransport(name))}>
      <App extra={<ScenarioMenu scenarios={scenarios} name={name} />} />
    </ClientContext>,
  );
} else {
  const { tauriTransport } = await import("@app/client/tauri");
  root.render(
    <ClientContext value={createClient(tauriTransport())}><App /></ClientContext>,
  );
}
