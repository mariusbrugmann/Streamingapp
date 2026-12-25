import { useCallback, useEffect, useRef, useState } from "react";
import { toAppError, type ListedItem } from "@app/client";
import { InstallDialog } from "../parts/InstallDialog.tsx";
import { Failure } from "../parts/Notice.tsx";
import { kindName, supplies, warningText } from "../format.ts";
import { go, goBackTo } from "../router.ts";
import { useApp, useClient } from "../state.ts";

type Loaded =
  | { at: "loading" }
  | { at: "failed"; message: string }
  | { at: "there"; listId: string; items: ListedItem[] };

/** Other addons that one of the user's addons lists. Nothing here comes from the app itself. */
export function AddonList({ installId, kind, id }: { installId: string; kind: string; id: string }) {
  const client = useClient();
  const addon = useApp((s) => s.addons.find((a) => a.installId === installId));
  const [loaded, setLoaded] = useState<Loaded>({ at: "loading" });
  const [open, setOpen] = useState<number | null>(null);
  const turn = useRef(0);
  const load = useCallback(async () => {
    const mine = ++turn.current;
    setLoaded({ at: "loading" });
    let next: Loaded;
    try {
      next = { at: "there", ...(await client.getAddonList(installId, kind, id)) };
    } catch (error) {
      next = { at: "failed", message: toAppError(error).message };
    }
    if (mine === turn.current) setLoaded(next);
  }, [client, installId, kind, id]);
  useEffect(() => {
    void load();
    return () => void turn.current++;
  }, [load]);

  const name = addon?.name ?? "an addon";
  const list = addon?.lists.find((l) => l.kind === kind && l.id === id);
  const installed = (index: number, as: string) => setLoaded((now) => now.at !== "there" ? now : {
    ...now, items: now.items.map((item, at) => at === index ? { ...item, installedAs: as } : item),
  });
  return (
    <>
      <div className="heading">
        <h1>Listed by {name}</h1>
        <button type="button" onClick={() => goBackTo("/addons")}>Back</button>
      </div>
      {list && addon && addon.lists.length > 1 && <h2>{list.name}</h2>}
      <p className="dim">This list comes from {name}, not from this app.</p>
      {loaded.at === "loading" && <p role="status">Loading</p>}
      {loaded.at === "failed" && (
        <Failure message={loaded.message} retry={() => void load()} />
      )}
      {loaded.at === "there" && !loaded.items.length && <p role="status">The list is empty.</p>}
      {loaded.at === "there" && loaded.items.length > 0 && (
        <ul className="addon-list" aria-label={`Listed by ${name}`}>
          {loaded.items.map((item, index) => (
            <li key={index}>
              <Entry item={item} look={() => setOpen(index)} />
            </li>
          ))}
        </ul>
      )}
      {open !== null && loaded.at === "there" && (
        <InstallDialog
          listed={{ listId: loaded.listId, index: open }}
          installed={(as) => installed(open, as)}
          close={() => setOpen(null)}
          show={() => go("/addons")}
        />
      )}
    </>
  );
}

function Entry({ item, look }: { item: ListedItem; look: () => void }) {
  const supplied = supplies(item.resources);
  return (
    <article aria-label={item.name}>
      <div className="what">
        <h3>{item.name}</h3>
        <p className="dim">
          <span>{item.displayUrl}</span> <span>version {item.version}</span>
        </p>
        {item.description && <p className="text">{item.description}</p>}
        {supplied.length > 0 && (
          <p>
            Supplies {supplied.join(", ").toLowerCase()} for{" "}
            {item.types.map(kindName).join(", ").toLowerCase()}.
          </p>
        )}
        {item.warnings.map((warning) => (
          <p key={warning} className="bad">{warningText(warning)}</p>
        ))}
      </div>
      <div className="controls">
        {item.installedAs
          ? <p>Installed</p>
          : <button type="button" aria-label={`Install ${item.name}`} onClick={look}>Install</button>}
      </div>
    </article>
  );
}
