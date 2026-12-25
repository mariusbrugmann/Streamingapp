import { useState } from "react";
import type { TorrentState } from "@app/client";
import { attempt, useApp, useClient } from "../state.ts";
import { ProxyDialog } from "./ProxyDialog.tsx";

const ENGINE: Record<TorrentState["engine"], string> = {
  off: "The app is not connected to anyone for torrents now.",
  starting: "Connecting for torrents",
  running: "The app is connected for torrents.",
};

function proxyText({ proxy, proxyHost, proxyPort }: TorrentState): string {
  if (proxy === "off") return "Torrents use your own connection.";
  if (!proxyHost) {
    return "The saved proxy could not be read. Torrents wait until you set it up again or remove it.";
  }
  const through = `Torrents go through ${proxyHost}, port ${proxyPort}.`;
  switch (proxy) {
    case "notTested": return `${through} It was not tested since the app started.`;
    case "checking": return `${through} Testing`;
    case "works": return `${through} It works.`;
    case "fails":
      return `${through} It did not answer, or refused the name and password. Torrents wait until `
        + "it works. They never go around it.";
  }
}

/** The way torrents take, and whether it works. */
export function TorrentProxy() {
  const client = useClient();
  const state = useApp((s) => s.torrents);
  const [editing, setEditing] = useState(false);
  const { proxy, proxyHost } = state;
  const checking = proxy === "checking";
  return (
    <>
      <h3>Proxy for torrents</h3>
      <p className="dim">
        A SOCKS5 proxy hides your IP address from the others. Only torrents use it.
      </p>
      <p role="status" className={proxy === "fails" ? "bad" : undefined}>{proxyText(state)}</p>
      <div className="actions">
        <button type="button" onClick={() => setEditing(true)}>
          {proxyHost ? "Change the proxy" : "Set up a proxy"}
        </button>
        {proxyHost && (
          <button
            type="button"
            // Not `disabled`, which would lose the focus.
            aria-disabled={checking}
            onClick={() => !checking && void attempt(client.testTorrentProxy())}
          >
            Test the proxy
          </button>
        )}
        {proxy !== "off" && (
          <button type="button" onClick={() => void attempt(client.removeTorrentProxy())}>
            Remove the proxy
          </button>
        )}
      </div>
      <p className="dim">{ENGINE[state.engine]}</p>
      {editing && <ProxyDialog now={state} close={() => setEditing(false)} />}
    </>
  );
}
