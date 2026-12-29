import { useEffect, useId, useRef, useState } from "react";
import type { AddonItem, MissingItem } from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { Confirm } from "../parts/Confirm.tsx";
import { Dialog } from "../parts/Dialog.tsx";
import { InstallDialog } from "../parts/InstallDialog.tsx";
import { Menu } from "../parts/Menu.tsx";
import { Notice } from "../parts/Notice.tsx";
import { kindName, supplies, wantsToKnow, warningText } from "../format.ts";
import { paths } from "../router.ts";
import { attempt, useApp, useClient } from "../state.ts";

export function Addons() {
  const client = useClient();
  const addons = useApp((s) => s.addons);
  const missing = useApp((s) => s.profiles.find((p) => p.active)?.missing) ?? [];
  const [open, setOpen] = useState<"install" | { remove: AddonItem } | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const [shown, setShown] = useState<string | null>(null);
  /** A menu that moves with its addon loses the keyboard on the way. */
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
      card(moved.installId)?.querySelector<HTMLButtonElement>(`[data-item="${by}"]`));
    const [first, second] = moved.by === -1 ? [up, down] : [down, up];
    (first?.ariaDisabled === "true" ? second : first)?.focus();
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
    <div className="actions">
      <a className="button quiet" href="#/profiles">Profiles</a>
      <button type="button" className="primary" onClick={() => setOpen("install")}>
        Install an addon
      </button>
    </div>
  );
  const empty = (below: boolean) => (
    <Notice below={below} title="Nothing is installed yet" action={below ? null : install}>
      Addons supply lists, details and videos. The app comes without any, so add the ones you
      use by their link.
    </Notice>
  );
  return (
    <>
      {addons.length || missing.length ? (
        <>
          <div className="heading">
            <h1>Addons</h1>
            {install}
          </div>
          {addons.length > 0 && (
            <p className="dim">Sources come from the main addons first, in this order.</p>
          )}
          {missing.length > 0 && <Missing items={missing} add={() => setOpen("install")} />}
          {!addons.length && empty(true)}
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
        empty(false)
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
        <Confirm
          title={`Remove ${open.remove.name}?`}
          action="Remove"
          keep="Keep it"
          confirm={() => void remove(open.remove)}
          close={() => setOpen(null)}
        >
          <p>
            Its titles and sources disappear from this profile. Unless another profile uses it, its
            address and settings are deleted from this PC, and you need its link to use it again.
          </p>
        </Confirm>
      )}
    </>
  );
}

/** Addons whose links did not come with an imported profile, or could not be read. */
function Missing({ items, add }: { items: MissingItem[]; add: () => void }) {
  const client = useClient();
  const dismiss = async ({ addonId }: MissingItem) => {
    const at = items.findIndex((item) => item.addonId === addonId);
    if (!(await attempt(client.forgetMissing(addonId)))) return;
    // The button that was pressed is gone.
    const left = document.querySelectorAll<HTMLElement>("[data-dismiss]");
    (left[Math.min(at, left.length - 1)] ?? document.querySelector("main"))?.focus();
  };
  const id = useId();
  return (
    <section className="missing">
      <h2 id={id}>To add again</h2>
      <p className="dim">
        The links of these addons did not come with the profile, or Windows can no longer open them.
        Their settings return once you add them.
      </p>
      <ul aria-labelledby={id}>
        {items.map((item, at) => (
          // One addon can be missing twice, with different settings.
          <li key={`${item.addonId} ${at}`}>
            <span>{item.name}</span>
            <button type="button" aria-label={`Add ${item.name}`} onClick={add}>Add</button>
            <button
              type="button"
              data-dismiss
              aria-label={`Dismiss ${item.name}`}
              onClick={() => void dismiss(item)}
            >
              Dismiss
            </button>
          </li>
        ))}
      </ul>
    </section>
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

  const actions: Record<string, () => void> = {
    "-1": () => move(-1), 1: () => move(1), configure, refresh: () => void refresh(), remove,
  };

  return (
    <article aria-label={name}>
      <div className="what">
        <h2>{name}</h2>
        <p className="dim">
          <span>{addon.displayUrl ?? "Pasted, without a link"}</span> <span>version {addon.version}</span>
        </p>
        <p role="status" className="dim">{checking ? "Checking" : ""}</p>
        <Health addon={addon} accept={() => void update({})} configure={configure} />
        {addon.description && <p className="text">{addon.description}</p>}
        {supplied.length > 0 && (
          <p>
            Supplies {supplied.join(", ").toLowerCase()} for{" "}
            {addon.types.map(kindName).join(", ").toLowerCase()}.
          </p>
        )}
        {wanted && <p>If you allow it, this addon can be told {wanted}.</p>}
        {addon.lists.map(({ kind, id, name: list }) => (
          <p key={`${kind}/${id}`}>
            <a href={`#${paths.addonList(installId, kind, id)}`} data-focus={`${installId}/${kind}/${id}`}>
              Addons it lists{addon.lists.length > 1 && `: ${list}`}
            </a>
          </p>
        ))}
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
              label="Test links and torrents before Play"
              on={addon.allowProbe}
              set={(allowProbe) => update({ allowProbe })}
            />
          </div>
        </details>
      </div>
      <div className="controls">
        <div className="first">
          <Toggle label="In use" on={addon.enabled} set={(enabled) => update({ enabled })} />
          <Menu
            label={`More for ${name}`}
            groups={[
              { name: "Order", items: [
                { key: "-1", name: "Move up", off: first, stays: true },
                { key: "1", name: "Move down", off: last, stays: true },
              ] },
              { name: "Addon", items: [
                ...(addon.configurable ? [{ key: "configure", name: "Configure" }] : []),
                { key: "refresh", name: "Check again", off: checking },
                { key: "remove", name: "Remove" },
              ] },
            ]}
            choose={(key) => actions[key]?.()}
            onOpen={nothing}
          />
        </div>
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

const nothing = () => {};

function Health({ addon, accept, configure }: {
  addon: AddonItem;
  accept: () => void;
  configure: () => void;
}) {
  switch (addon.health) {
    case "ok": return null;
    case "unreachable":
      return <p className="bad">It could not be reached.</p>;
    case "needsConfiguration":
      return (
        <div className="failure">
          <span>It needs its settings. Open its page and install the new link.</span>
          {addon.configurable && (
            <button type="button" aria-label={`Configure ${addon.name}`} onClick={configure}>
              Configure
            </button>
          )}
        </div>
      );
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
        className="switch"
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
