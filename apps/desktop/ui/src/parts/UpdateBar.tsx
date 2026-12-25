import { useRef, useState } from "react";
import type { UpdateState } from "@app/client";
import { attempt, useApp, useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";

/** Says that there is a new version. It never interrupts, and goes away when asked to. */
export function UpdateBar() {
  const client = useClient();
  const update = useApp((s) => s.update);
  const [reading, setReading] = useState(false);
  const bar = useRef<HTMLElement>(null);
  const install = () => {
    // The button that was pressed goes away.
    bar.current?.focus();
    void attempt(client.installUpdate());
  };
  const dismiss = () => {
    document.querySelector("main")?.focus();
    void attempt(client.dismissUpdate());
  };
  const later = <button type="button" onClick={dismiss}>Later</button>;
  const message = said(update);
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
      {update.type === "available" && (
        <>
          {update.notes && (
            <button type="button" onClick={() => setReading(true)}>What’s new</button>
          )}
          <button type="button" className="primary" onClick={install}>Update</button>
          {later}
        </>
      )}
      {update.type === "downloading" && (
        <progress aria-label="Download" max={100} value={update.percent ?? undefined} />
      )}
      {update.type === "failed" && (
        <>
          <button type="button" onClick={install}>Try again</button>
          {later}
        </>
      )}
      {reading && update.type === "available" && (
        <Dialog title={`What’s new in version ${update.version}`} close={() => setReading(false)}>
          <p className="text notes" tabIndex={0}>{update.notes}</p>
          <div className="actions">
            <button type="button" onClick={() => setReading(false)}>Close</button>
          </div>
        </Dialog>
      )}
    </section>
  );
}

/** Without the percentage, which would be read out at every step. */
function said(update: UpdateState): string {
  switch (update.type) {
    case "available": return `Version ${update.version} is available`;
    case "downloading":
      return `Downloading version ${update.version}. The app restarts when it is ready and nothing plays.`;
    case "ready": return `Installing version ${update.version}. The app starts again by itself.`;
    case "failed": return update.message;
    default: return "";
  }
}
