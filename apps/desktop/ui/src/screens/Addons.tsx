import { useEffect, useRef, useState } from "react";
import type { AddonItem } from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { Dialog } from "../parts/Dialog.tsx";
import { InstallDialog } from "../parts/InstallDialog.tsx";
import { Notice } from "../parts/Notice.tsx";
import { kindName, supplies, wantsToKnow, warningText } from "../format.ts";
import { attempt, useApp, useClient } from "../state.ts";

export function Addons() {
  const client = useClient();
  const addons = useApp((s) => s.addons);
  const [open, setOpen] = useState<"install" | { remove: AddonItem } | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const [shown, setShown] = useState<string | null>(null);
  /** A button that moves with its addon loses the keyboard on the way. */
  const [moved, setMoved] = useState<{ installId: string; by: -1 | 1 } | null>(null);

  const card = (installId: string) =>
    list.current?.querySelector<HTMLElement>(`[data-addon="${CSS.escape(installId)}"]`);
  useEffect(() => {
    if (!shown || open) return;
    card(shown)?.scrollIntoView({ block: "nearest" });
    card(shown)?.focus();
    setShown(null);
  }, [shown, open]);
  useEffect(() => {
    if (!moved) return;
    const [up, down] = [-1, 1].map((by) =>
      card(moved.installId)?.querySelector<HTMLButtonElement>(`[data-move="${by}"]`));
    const [first, second] = moved.by === -1 ? [up, down] : [down, up];
    (first?.disabled ? second : first)?.focus();
    setMoved(null);
  }, [addons, moved]);

  const move = async (index: number, by: -1 | 1) => {
    const ids = addons.map((a) => a.installId);
    const [installId] = ids.splice(index, 1);
    ids.splice(index + by, 0, installId!);
    if (await attempt(client.reorderAddons(ids))) setMoved({ installId: installId!, by });
  };
  const remove = async ({ installId }: AddonItem) => {
    setOpen(null);
    await attempt(client.removeAddon(installId));
    // The button that was pressed is gone.
    list.current?.closest("main")?.focus();
  };

  const install = (
    <button type="button" className="primary" onClick={() => setOpen("install")}>
      Install an addon
    </button>
  );
  return (
    <>
      {addons.length ? (
        <>
          <div className="heading">
            <h1>Addons</h1>
            {install}
          </div>
          <p className="dim">Sources come from the main addons first, in this order.</p>
          <ul className="addon-list" aria-label="Installed" ref={list}>
            {addons.map((addon, index) => (
              <li key={addon.installId} data-addon={addon.installId} tabIndex={-1}>
                <Card
                  addon={addon}
                  first={index === 0}
                  last={index === addons.length - 1}
                  move={(by) => void move(index, by)}
                  remove={() => setOpen({ remove: addon })}
                />
              </li>
            ))}
          </ul>
        </>
      ) : (
        <Notice title="Nothing is installed yet" action={install}>
          Addons supply lists, details and videos. The app comes without any, so add the ones you
          use by their link.
        </Notice>
      )}
      {open === "install" && (
        <InstallDialog
          close={() => setOpen(null)}
          show={(installId) => {
            setOpen(null);
            setShown(installId);
          }}
        />
      )}
      {open && open !== "install" && (
        <Dialog title={`Remove ${open.remove.name}?`} close={() => setOpen(null)}>
          <p>
            Its titles and sources disappear from the app, and its address and settings are deleted
            from this PC. To use it again you need its link.
          </p>
          <div className="actions">
            <button type="button" onClick={() => setOpen(null)}>Keep it</button>
            <button type="button" className="danger" onClick={() => void remove(open.remove)}>
              Remove
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}

const SHARING = [
  {
    resource: "player", switch: "sharePlayback", label: "Share what I play",
    what: "Which film or episode you play, how far you are, and when you start, pause, seek and stop",
  },
  {
    resource: "library", switch: "shareLibrary", label: "Share library changes",
    what: "Every title that you add to or remove from your library or mark as watched",
  },
] as const;
type Sharing = (typeof SHARING)[number];

function hostOf({ displayUrl }: AddonItem): string {
  try {
    return new URL(displayUrl ?? "").host;
  } catch {
    return "the addon’s own server";
  }
}

function Card({ addon, first, last, move, remove }: {
  addon: AddonItem;
  first: boolean;
  last: boolean;
  move: (by: -1 | 1) => void;
  remove: () => void;
}) {
  const client = useClient();
  const [checking, setChecking] = useState(false);
  const [asking, setAsking] = useState<Sharing | null>(null);
  const { installId, name } = addon;
  const supplied = supplies(addon.resources);
  const wanted = wantsToKnow(addon.resources);
  const update = (patch: Parameters<typeof client.updateAddon>[1]) =>
    attempt(client.updateAddon(installId, patch));
  const configure = () => void attempt(client.openConfiguration({ type: "installed", installId }));
  const refresh = async () => {
    setChecking(true);
    await attempt(client.refreshAddon(installId));
    setChecking(false);
  };

  return (
    <article aria-label={name}>
      <div className="what">
        <h2>{name}</h2>
        <p className="dim">
          <span>{addon.displayUrl ?? "Pasted, without a link"}</span> <span>version {addon.version}</span>
        </p>
        <Health addon={addon} accept={() => void update({})} />
        {addon.description && <p className="text">{addon.description}</p>}
        {supplied.length > 0 && (
          <p>
            Supplies {supplied.join(", ").toLowerCase()} for{" "}
            {addon.types.map(kindName).join(", ").toLowerCase()}.
          </p>
        )}
        {wanted && <p>If you allow it, this addon can be told {wanted}.</p>}
        {addon.warnings.map((warning) => (
          <p key={warning} className="bad">{warningText(warning)}</p>
        ))}
        <details>
          <summary>More settings</summary>
          <div className="choices">
            <Choice
              label="Longest wait"
              value={String(addon.timeoutMs)}
              options={[...new Set([3000, 4000, 5000, addon.timeoutMs])].sort().map((ms) => ({
                value: String(ms), name: `${ms / 1000} seconds`,
              }))}
              onChange={(ms) => void update({ timeoutMs: Number(ms) })}
            />
            <Toggle
              label="Test links before Play"
              on={addon.allowProbe}
              set={(allowProbe) => update({ allowProbe })}
            />
          </div>
        </details>
      </div>
      <div className="controls">
        <Toggle label="In use" on={addon.enabled} set={(enabled) => update({ enabled })} />
        <Choice
          label="Role"
          value={addon.tier}
          options={[{ value: "primary", name: "Main" }, { value: "backup", name: "Backup" }]}
          onChange={(tier) => void update({ tier })}
        />
        {addon.resources.includes("meta") && (
          <Toggle
            label="Ask first for details"
            on={addon.pinnedForMeta}
            set={(on) => attempt(client.pinMetaAddon(on ? installId : null))}
          />
        )}
        {SHARING.filter(({ resource }) => addon.resources.includes(resource)).map((sharing) => (
          <Toggle
            key={sharing.resource}
            label={sharing.label}
            on={addon[sharing.switch]}
            set={async (on) => {
              if (on) setAsking(sharing);
              else await update({ [sharing.switch]: false });
            }}
          />
        ))}
        <div className="actions">
          {([-1, 1] as const).map((by) => (
            <button
              key={by}
              type="button"
              data-move={by}
              aria-label={`Move ${name} ${by < 0 ? "up" : "down"}`}
              disabled={by < 0 ? first : last}
              onClick={() => move(by)}
            >
              {by < 0 ? "Up" : "Down"}
            </button>
          ))}
          {addon.configurable && (
            <button type="button" aria-label={`Configure ${name}`} onClick={configure}>
              Configure
            </button>
          )}
          <button
            type="button"
            aria-label={`${checking ? "Checking" : "Check again"}: ${name}`}
            disabled={checking}
            onClick={() => void refresh()}
          >
            {checking ? "Checking" : "Check again"}
          </button>
          <button type="button" aria-label={`Remove ${name}`} onClick={remove}>Remove</button>
        </div>
      </div>
      {asking && (
        <Dialog title={`Share this with ${name}?`} close={() => setAsking(null)}>
          <p>{asking.what} is sent to <strong>{hostOf(addon)}</strong>.</p>
          <p>Whoever runs the addon can keep that. You can turn it off here at any time.</p>
          <div className="actions">
            <button type="button" onClick={() => setAsking(null)}>Cancel</button>
            <button
              type="button"
              className="primary"
              onClick={() => {
                setAsking(null);
                void update({ [asking.switch]: true });
              }}
            >
              Share it
            </button>
          </div>
        </Dialog>
      )}
    </article>
  );
}

function Health({ addon, accept }: { addon: AddonItem; accept: () => void }) {
  switch (addon.health) {
    case "ok": return null;
    case "unreachable":
      return <p className="bad">It could not be reached.</p>;
    case "needsConfiguration":
      return <p className="bad">It needs its settings. Open its page and install the new link.</p>;
    case "changed":
      return (
        <div className="failure">
          <span>It now offers something else than when you installed it.</span>
          <button type="button" onClick={accept}>Keep it</button>
        </div>
      );
  }
}

/** Shows the new value while the app is still saving it. */
function Toggle({ label, on, set }: {
  label: string;
  on: boolean;
  set: (on: boolean) => Promise<unknown>;
}) {
  const [saving, setSaving] = useState<boolean | null>(null);
  return (
    <label className="toggle">
      <input
        type="checkbox"
        checked={saving ?? on}
        onChange={(event) => {
          setSaving(event.target.checked);
          void set(event.target.checked).finally(() => setSaving(null));
        }}
      />
      {label}
    </label>
  );
}
