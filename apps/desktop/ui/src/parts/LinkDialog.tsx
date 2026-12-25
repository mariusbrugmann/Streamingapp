import type { LinkTarget } from "@app/client";
import { attempt, useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";

export type WebLink = { target: LinkTarget; site: string };

/** Says where a link goes before the browser opens it. */
export function LinkDialog({ link, close }: { link: WebLink; close: () => void }) {
  const client = useClient();
  const open = () => {
    void attempt(client.openLink(link.target));
    close();
  };
  return (
    <Dialog title="Open a web page?" close={close}>
      <p>This link opens <strong>{link.site}</strong> in your browser.</p>
      <div className="actions">
        <button type="button" className="primary" onClick={open}>Open in browser</button>
        <button type="button" onClick={close}>Cancel</button>
      </div>
    </Dialog>
  );
}
