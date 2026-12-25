import type { Notice } from "@app/client";
import { useEffect, useState } from "react";
import { attempt, useClient } from "../state.ts";

/** The licences of everything the app contains. */
export function Notices() {
  const client = useClient();
  const [items, setItems] = useState<Notice[] | null>(null);
  useEffect(() => {
    void attempt(client.getNotices().then(setItems));
  }, [client]);
  return (
    <>
      <h1>Licences</h1>
      <p><a href="#/settings">Back to the settings</a></p>
      <p>
        The app itself is under the GNU General Public License, version 3 or later. It contains
        the work of many others, under these licences.
      </p>
      {items?.map((item) => <Text key={`${item.name} ${item.version}`} {...item} />)}
    </>
  );
}

/** The texts are long, so only an open one is part of the page. */
function Text({ name, version, licence, address, text }: Notice) {
  const [open, setOpen] = useState(false);
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{name} {version} <span className="dim">{licence}</span></summary>
      {open && (
        <>
          <p className="dim">{address}</p>
          <pre tabIndex={0} role="region" aria-label={`Licence of ${name}`}>{text}</pre>
        </>
      )}
    </details>
  );
}
