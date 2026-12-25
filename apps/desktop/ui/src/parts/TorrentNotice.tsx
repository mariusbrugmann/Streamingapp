import { useEffect, useRef } from "react";
import { attempt, useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";

/** Asked once, before the first torrent. `cancel` closes it without an answer. */
export function TorrentNotice({ cancel }: { cancel: () => void }) {
  const client = useClient();
  const refuse = useRef<HTMLButtonElement>(null);
  // Pressing Enter without reading must not accept anything.
  useEffect(() => refuse.current?.focus(), []);
  const answer = (accept: boolean) => void attempt(client.answerTorrentNotice(accept));
  return (
    <Dialog title="Torrents work differently" close={cancel}>
      <p>
        While you watch, the video is also uploaded to other people, and everyone sharing it can
        see your IP address. Some networks and countries restrict this. You are responsible for
        what you play.
      </p>
      <div className="actions">
        <button type="button" onClick={() => answer(true)}>Use torrents</button>
        <button type="button" ref={refuse} onClick={() => answer(false)}>Keep torrents off</button>
        <button type="button" onClick={cancel}>Cancel</button>
      </div>
    </Dialog>
  );
}
