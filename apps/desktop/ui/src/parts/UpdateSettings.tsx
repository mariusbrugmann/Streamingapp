import type { UpdateState } from "@app/client";
import { attempt, useApp, useClient, useSettings } from "../state.ts";
import { Switch } from "./Switch.tsx";
import { WhatIsNew } from "./WhatIsNew.tsx";

export function UpdateSettings() {
  const client = useClient();
  const [settings, change] = useSettings();
  const about = useApp((s) => s.about);
  const update = useApp((s) => s.update);
  const plays = useApp((s) => !!s.player.sessionId);
  const { status, latestVersion, currentVersion } = update;
  const isNewer = !!latestVersion && latestVersion !== currentVersion;

  // One button, which stays, so that it keeps the focus while it changes.
  const busy = ["checking", "downloading", "installing"].includes(status);
  const [label, start] =
    status === "ready" || status === "installing"
      ? ["Restart and install", client.installUpdate] as const
      : status === "available" || status === "downloading" || (status === "checking" && isNewer)
        ? ["Download", client.downloadUpdate] as const
        : status === "error"
          ? ["Try again", isNewer ? client.downloadUpdate : client.checkForUpdate] as const
          : ["Check for updates", client.checkForUpdate] as const;
  return (
    <>
      <dl>
        <div><dt>This app</dt><dd>{about.version}</dd></div>
        <div><dt>Player</dt><dd>{about.playerVersion}</dd></div>
        <div><dt>Torrent engine</dt><dd>{about.torrentEngineVersion}</dd></div>
        {status !== "unsupported" && (
          <div>
            <dt>Last checked</dt>
            <dd>
              {update.lastCheckedMs === null ? "Not yet"
                : new Date(update.lastCheckedMs).toLocaleString(undefined, {
                  dateStyle: "medium", timeStyle: "short",
                })}
            </dd>
          </div>
        )}
      </dl>
      <p role="status" className={status === "error" ? "bad" : undefined}>{said(update)}</p>
      {status === "downloading" && (
        <div className="actions">
          <progress aria-label="Download" max={100} value={update.downloadPercent ?? undefined} />
          {update.downloadPercent !== null && <span className="dim">{update.downloadPercent}%</span>}
        </div>
      )}
      {status === "ready" && plays && (
        <p>This stops what plays. Its place is saved.</p>
      )}
      {status !== "unsupported" && (
        <>
          <div className="actions">
            <button
              type="button"
              className={isNewer ? "primary" : undefined}
              // Not `disabled`, which would lose the focus.
              aria-disabled={busy}
              onClick={() => !busy && void attempt(start())}
            >
              {label}
            </button>
            {isNewer && <WhatIsNew />}
            {isNewer && ["available", "error", "checking"].includes(status) && (
              <button
                type="button"
                aria-disabled={busy}
                onClick={() => !busy && void attempt(client.checkForUpdate())}
              >
                Check for updates
              </button>
            )}
          </div>
          <Switch
            label="Look for new versions"
            on={settings.lookForUpdates}
            change={(lookForUpdates) => change((now) => ({ ...now, lookForUpdates }))}
          >
            The app asks GitHub once a day, and at every start while a new version waits. GitHub
            sees your IP address. Nothing is downloaded or installed until you say so.
          </Switch>
        </>
      )}
    </>
  );
}

function said({ status, latestVersion, message }: UpdateState): string {
  switch (status) {
    case "idle": return "The app has not looked for a new version since it started.";
    case "checking": return "Looking for a new version";
    case "upToDate": return "This is the newest version.";
    case "available": return `Version ${latestVersion} is available.`;
    case "downloading": return `Downloading version ${latestVersion}`;
    case "ready": return `Version ${latestVersion} is ready to install.`;
    case "installing": return `Installing version ${latestVersion}. The app starts again by itself.`;
    case "error": return message ?? "";
    case "unsupported": return "This copy of the app cannot update itself.";
  }
}
