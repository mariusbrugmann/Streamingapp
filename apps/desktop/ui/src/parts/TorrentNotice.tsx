import { useEffect, useRef } from "react";
import { attempt, useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";

/** Asked once, before the first torrent. `cancel` closes it without an answer. */
export function TorrentNotice({ cancel, answered }: {
  cancel: () => void;
  answered?: (accept: boolean) => void;
}) {
  const client = useClient();
  const refuse = useRef<HTMLButtonElement>(null);
  // Pressing Enter without reading must not accept anything.
  useEffect(() => refuse.current?.focus(), []);
  const answer = async (accept: boolean) => {
    if (await attempt(client.answerTorrentNotice(accept))) answered?.(accept);
  };
  return (
    <Dialog title="Torrents work differently" close={cancel}>
      <p>
        To see which torrents work, the app tests several of them as soon as you open a title, even
        before you press Play. It connects to other people, who can see your IP address. During
        such a test and while you watch, parts of the video are also uploaded to them. Some networks
        and countries restrict this. You are responsible for what you play.
      </p>
      <div className="actions">
        <button type="button" onClick={() => void answer(true)}>Use torrents</button>
        <button type="button" ref={refuse} onClick={() => void answer(false)}>Keep torrents off</button>
        <button type="button" onClick={cancel}>Cancel</button>
      </div>
    </Dialog>
  );
}
