import { useState } from "react";
import { attempt, useApp, useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";

/** A button for the notes about a new version. Without notes there is nothing to press. */
export function WhatIsNew() {
  const client = useClient();
  const { notes, latestVersion } = useApp((s) => s.update);
  const [reading, setReading] = useState(false);
  if (!notes) return null;
  return (
    <>
      <button type="button" onClick={() => setReading(true)}>What’s new</button>
      {reading && (
        <Dialog title={`What’s new in version ${latestVersion}`} close={() => setReading(false)}>
          <p className="text notes" tabIndex={0}>{notes}</p>
          <div className="actions">
            <button type="button" onClick={() => setReading(false)}>Close</button>
            <button
              type="button"
              onClick={() => void attempt(client.openLink({ type: "releasePage" }))}
            >
              Show on GitHub
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}
