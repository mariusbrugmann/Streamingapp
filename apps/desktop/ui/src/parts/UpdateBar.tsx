import { useRef } from "react";
import type { UpdateState } from "@app/client";
import { attempt, useApp, useClient } from "../state.ts";
import { WhatIsNew } from "./WhatIsNew.tsx";

/** Says that there is a new version. It never interrupts, and goes away when asked to. */
export function UpdateBar() {
  const client = useClient();
  const update = useApp((s) => s.update);
  const bar = useRef<HTMLElement>(null);
  const start = (work: Promise<void>) => {
    // The button that was pressed goes away.
    bar.current?.focus();
    void attempt(work);
  };
  const dismiss = () => {
    document.querySelector("main")?.focus();
    void attempt(client.dismissUpdate());
  };
  const { status } = update;
  const message = update.hidden ? "" : said(update);
  return (
    // Always there, because what appears together with its text is not read out. Without a name it
    // is no place of its own.
    <section
      ref={bar}
      tabIndex={-1}
      aria-label={message ? "New version" : undefined}
      className="update"
    >
      <p role="status">{message}</p>
      {message && (
        <>
          {status === "available" && <WhatIsNew />}
          {status === "available" && (
            <button type="button" className="primary" onClick={() => start(client.downloadUpdate())}>
              Download
            </button>
          )}
          {status === "downloading" && (
            <progress aria-label="Download" max={100} value={update.downloadPercent ?? undefined} />
          )}
          {status === "ready" && (
            <button type="button" className="primary" onClick={() => start(client.installUpdate())}>
              Restart and install
            </button>
          )}
          {status === "error" && (
            <button type="button" onClick={() => start(client.downloadUpdate())}>Try again</button>
          )}
          {["available", "ready", "error"].includes(status) && (
            <button type="button" onClick={dismiss}>Later</button>
          )}
        </>
      )}
    </section>
  );
}

/** Without the percentage, which would be read out at every step. */
function said({ status, latestVersion, message }: UpdateState): string {
  switch (status) {
    case "available": return `Version ${latestVersion} is available`;
    case "downloading": return `Downloading version ${latestVersion}`;
    case "ready": return `Version ${latestVersion} is ready to install`;
    case "installing": return `Installing version ${latestVersion}. The app starts again by itself.`;
    case "error": return message ?? "";
    default: return "";
  }
}
