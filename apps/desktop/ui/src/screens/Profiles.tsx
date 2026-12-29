import { useEffect, useRef, useState, type FormEvent } from "react";
import { toAppError, type ImportedAddon, type ProfileItem } from "@app/client";
import { Confirm } from "../parts/Confirm.tsx";
import { Dialog } from "../parts/Dialog.tsx";
import { Field } from "../parts/Field.tsx";
import { attempt, useApp, useClient } from "../state.ts";

const LONGEST_NAME = 50;
const LARGEST_FILE = 10 * 1024 * 1024;

type Open =
  | { what: "create" | "read" }
  | { what: "rename" | "duplicate" | "export" | "delete"; profile: ProfileItem };

export function Profiles() {
  const client = useClient();
  const profiles = useApp((s) => s.profiles);
  const [open, setOpen] = useState<Open | null>(null);
  const [said, setSaid] = useState("");
  const list = useRef<HTMLUListElement>(null);
  const close = () => setOpen(null);
  const nowUsed = (name: string) => {
    close();
    setSaid(`“${name.trim()}” is now in use.`);
  };

  const use = async ({ id, name }: ProfileItem) => {
    if (!(await attempt(client.switchProfile(id)))) return;
    nowUsed(name);
    // The button that was pressed is gone.
    list.current?.querySelector<HTMLElement>(`[data-profile="${CSS.escape(id)}"]`)?.focus();
  };
  const remove = async ({ id, name }: ProfileItem) => {
    close();
    if (!(await attempt(client.deleteProfile(id)))) return;
    setSaid(`“${name}” is deleted.`);
    list.current?.closest("main")?.focus();
  };

  return (
    <>
      <div className="heading">
        <h1>Profiles</h1>
        <div className="actions">
          <button type="button" onClick={() => setOpen({ what: "read" })}>Import a profile</button>
          <button type="button" className="primary" onClick={() => setOpen({ what: "create" })}>
            New profile
          </button>
        </div>
      </div>
      <p className="dim">
        Each profile has its own addons and source filters. The library and all other settings are
        shared.
      </p>
      <p role="status" className="hidden">{said}</p>
      <ul className="profile-list" aria-label="Profiles" ref={list}>
        {profiles.map((profile) => {
          const { id, name, active, addonCount, missing } = profile;
          const button = (what: "rename" | "duplicate" | "export" | "delete", label: string) => (
            <button
              type="button"
              className="quiet"
              aria-label={`${label} ${name}`}
              onClick={() => setOpen({ what, profile })}
            >
              {label}
            </button>
          );
          const again = `${addons(missing.length)} to add again`;
          return (
            <li key={id} data-profile={id} tabIndex={-1}>
              <div>
                <h2>{name}</h2>
                <p className="line">
                  {active && <span className="good">In use</span>}
                  <span className="dim">{addonCount ? addons(addonCount) : "No addons"}</span>
                  {missing.length > 0 &&
                    (active ? <a href="#/addons">{again}</a> : <span>{again}</span>)}
                </p>
              </div>
              <div className="actions">
                {!active && (
                  <button type="button" aria-label={`Use ${name}`} onClick={() => void use(profile)}>
                    Use
                  </button>
                )}
                {button("rename", "Rename")}
                {button("duplicate", "Duplicate")}
                {button("export", "Export")}
                {profiles.length > 1 && button("delete", "Delete")}
              </div>
            </li>
          );
        })}
      </ul>
      {open?.what === "create" && (
        <Dialog title="New profile" close={close}>
          <p>It starts without addons and is used at once.</p>
          <NameForm
            action="Create"
            save={(name) => client.createProfile(name)}
            saved={nowUsed}
            close={close}
          />
        </Dialog>
      )}
      {open?.what === "rename" && (
        <Dialog title={`Rename ${open.profile.name}`} close={close}>
          <NameForm
            initial={open.profile.name}
            action="Rename"
            save={(name) => client.renameProfile(open.profile.id, name)}
            saved={(name) => {
              close();
              setSaid(`Renamed to “${name.trim()}”.`);
            }}
            close={close}
          />
        </Dialog>
      )}
      {open?.what === "duplicate" && (
        <Dialog title={`Duplicate ${open.profile.name}`} close={close}>
          <p>The copy has the same addons and filters and is used at once.</p>
          <NameForm
            initial={copyName(open.profile.name, profiles)}
            action="Duplicate"
            save={(name) => client.duplicateProfile(open.profile.id, name)}
            saved={nowUsed}
            close={close}
          />
        </Dialog>
      )}
      {open?.what === "export" && <ExportDialog profile={open.profile} close={close} />}
      {open?.what === "read" && <ImportDialog saved={nowUsed} close={close} />}
      {open?.what === "delete" && (
        <Confirm
          title={`Delete ${open.profile.name}?`}
          action="Delete"
          confirm={() => void remove(open.profile)}
          close={close}
        >
          <p>
            Its filters and its choice of addons are deleted.
            {open.profile.active && " Another profile is used instead."}
          </p>
          <p>{lost(open.profile)}</p>
        </Confirm>
      )}
    </>
  );
}

function addons(count: number): string {
  return `${count} ${count === 1 ? "addon" : "addons"}`;
}

function lost({ onlyHere, addonCount }: ProfileItem): string {
  if (!addonCount) return "It has no addons.";
  if (!onlyHere.length) return "Every addon in it is also in another profile.";
  return `These addons are in no other profile, so their links are deleted from this PC too: ${
    onlyHere.join(", ")}.`;
}

function copyName(name: string, profiles: ProfileItem[]): string {
  const taken = new Set(profiles.map((profile) => profile.name.toLowerCase()));
  for (let count = 1; ; count++) {
    const end = count > 1 ? ` copy ${count}` : " copy";
    const copy = [...name].slice(0, LONGEST_NAME - end.length).join("").trimEnd() + end;
    if (!taken.has(copy.toLowerCase())) return copy;
  }
}

/** Asks for a name. One that is refused can be changed. */
function NameForm({ initial = "", action, save, saved, close }: {
  initial?: string;
  action: string;
  save: (name: string) => Promise<void>;
  saved: (name: string) => void;
  close: () => void;
}) {
  const [name, setName] = useState(initial);
  const [problem, setProblem] = useState<string>();
  const [busy, setBusy] = useState(false);
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    const input = form.current?.querySelector("input");
    input?.focus();
    input?.select();
  }, []);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    try {
      await save(name);
      saved(name);
    } catch (error) {
      setProblem(toAppError(error).message);
      setBusy(false);
    }
  };
  return (
    <form ref={form} onSubmit={(event) => void submit(event)}>
      <Field label="Name" problem={problem}>
        {(about) => (
          <input
            {...about}
            autoComplete="off"
            spellCheck={false}
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              setProblem(undefined);
            }}
          />
        )}
      </Field>
      <div className="actions">
        <button type="submit" className="primary">{action}</button>
        <button type="button" onClick={close}>Cancel</button>
      </div>
    </form>
  );
}

function ExportDialog({ profile, close }: { profile: ProfileItem; close: () => void }) {
  const client = useClient();
  const [withLinks, setWithLinks] = useState(false);
  const [busy, setBusy] = useState(false);
  const [file, setFile] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const save = async () => {
    setBusy(true);
    setProblem(null);
    try {
      setFile(await client.exportProfile(profile.id, withLinks));
    } catch (error) {
      setProblem(toAppError(error).message);
      setBusy(false);
    }
  };
  if (file) {
    return (
      <Dialog title={`Export ${profile.name}`} close={close}>
        <p role="status">Saved as “{file}” in your Downloads folder.</p>
        <div className="actions">
          <button type="button" className="primary" autoFocus onClick={close}>Done</button>
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog title={`Export ${profile.name}`} close={close}>
      <p>
        Saves its filters and the names of its addons in a file. Without links, the addons have to be
        added again by whoever imports it.
      </p>
      <label className="toggle">
        <input
          type="checkbox"
          checked={withLinks}
          onChange={(event) => setWithLinks(event.target.checked)}
        />
        Include addon links
      </label>
      {withLinks && (
        <p role="alert" className="bad">
          Anyone with this file can use your addons, and any account in their links.
        </p>
      )}
      {problem && <p role="alert" className="bad">{problem}</p>}
      <div className="actions">
        <button type="button" className="primary" disabled={busy} onClick={() => void save()}>
          Export
        </button>
        <button type="button" onClick={close}>Cancel</button>
      </div>
    </Dialog>
  );
}

type Found = { text: string; name: string; addons: ImportedAddon[] };

function ImportDialog({ saved, close }: { saved: (name: string) => void; close: () => void }) {
  const client = useClient();
  const [found, setFound] = useState<Found | null>(null);
  const [problem, setProblem] = useState<string>();
  /** Goes up with every file, so that a slow answer about an earlier one is recognised. */
  const turn = useRef(0);
  const read = async (file: File | undefined) => {
    if (!file) return;
    const mine = ++turn.current;
    setFound(null);
    setProblem(undefined);
    if (file.size > LARGEST_FILE) return setProblem("This file is too large to be a profile.");
    let text: string;
    try {
      text = await file.text();
    } catch {
      if (mine === turn.current) setProblem("The file could not be read.");
      return;
    }
    try {
      const preview = await client.inspectImport(text);
      if (mine === turn.current) setFound({ ...preview, text });
    } catch (error) {
      if (mine === turn.current) setProblem(toAppError(error).message);
    }
  };
  const names = (included: boolean) =>
    found?.addons.filter((a) => a.included === included).map((a) => a.name).join(", ");
  return (
    <Dialog title="Import a profile" close={close}>
      <Field label="Profile file">
        {(about) => (
          <input
            {...about}
            type="file"
            accept=".json,application/json"
            onChange={(event) => {
              void read(event.target.files?.[0]);
              // So that the same file can be chosen again after it was changed.
              event.target.value = "";
            }}
          />
        )}
      </Field>
      {problem && <p role="alert" className="bad">{problem}</p>}
      {found ? (
        <>
          <dl>
            {names(true) && <div><dt>Ready to use</dt><dd>{names(true)}</dd></div>}
            {names(false) && <div><dt>To add again</dt><dd>{names(false)}</dd></div>}
          </dl>
          {!found.addons.length && <p>It has no addons.</p>}
          <p className="dim">It becomes a new profile and is used at once.</p>
          <NameForm
            key={turn.current}
            initial={found.name}
            action="Import"
            save={(name) => client.importProfile(found.text, name)}
            saved={saved}
            close={close}
          />
        </>
      ) : (
        <div className="actions"><button type="button" onClick={close}>Cancel</button></div>
      )}
    </Dialog>
  );
}
