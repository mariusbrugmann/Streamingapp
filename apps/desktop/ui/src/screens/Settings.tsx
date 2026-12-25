import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import type { Quality, RecentStart, Settings as Saved } from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { Confirm } from "../parts/Confirm.tsx";
import { FilterFields } from "../parts/FilterFields.tsx";
import { LanguageList } from "../parts/LanguageList.tsx";
import { TorrentSettings } from "../parts/TorrentSettings.tsx";
import { qualityName } from "../format.ts";
import { go } from "../router.ts";
import {
  attempt, forgetPages, useApp, useClient, useProfileName, useSettings,
} from "../state.ts";

const QUALITIES: Quality[] = ["auto", 2160, 1440, 1080, 720, "lower"];
const COLOURS = [{ value: "white", name: "White" }, { value: "yellow", name: "Yellow" }] as const;
const SIZE_STEP = 10;

export function Settings() {
  const profile = useProfileName();
  const page = useRef<HTMLDivElement>(null);
  const [cleared, setCleared] = useState(0);
  const sections: [name: string, content: ReactNode][] = [
    ["Playback", <Playback />],
    ["Languages", <Languages />],
    ["Subtitles", <Subtitles />],
    [`Source filters for ${profile}`, (
      <FilterFields
        key={profile}
        foot={(clear) => <button type="button" onClick={clear}>Clear all filters</button>}
      />
    )],
    ["Torrents", <TorrentSettings />],
    ["Links", <Links />],
    ["Privacy", <Privacy clearedStarts={() => setCleared((n) => n + 1)} />],
    ["Diagnostics", <Diagnostics key={cleared} />],
    ["About", <About />],
  ];
  const show = (index: number) => {
    const heading = page.current?.querySelectorAll<HTMLElement>("section > h2")[index];
    heading?.scrollIntoView({ block: "start" });
    heading?.focus({ preventScroll: true });
  };
  return (
    <div ref={page} className="settings-page">
      <h1>Settings</h1>
      <nav aria-label="Sections">
        {sections.map(([name], at) => (
          <button key={at} type="button" onClick={() => show(at)}>
            {name.startsWith("Source filters") ? "Source filters" : name}
          </button>
        ))}
      </nav>
      <div>
        {sections.map(([name, content], at) => <Section key={at} name={name}>{content}</Section>)}
      </div>
    </div>
  );
}

function Section({ name, children }: { name: string; children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id}>
      <h2 id={id} tabIndex={-1}>{name}</h2>
      {children}
    </section>
  );
}

/** Changes one part of the settings. */
function usePart<K extends "playback" | "languages" | "subtitleStyle">(
  name: K,
): [Saved[K], (change: Partial<Saved[K]>) => void] {
  const [settings, change] = useSettings();
  return [settings[name], (part) =>
    change((now) => ({ ...now, [name]: { ...now[name], ...part } }))];
}

function Switch({ label, on, change, children }: {
  label: string;
  on: boolean;
  change: (on: boolean) => void;
  /** What it means. */
  children?: ReactNode;
}) {
  const about = useId();
  return (
    <div>
      <label className="toggle">
        <input
          type="checkbox"
          checked={on}
          aria-describedby={children ? about : undefined}
          onChange={(event) => change(event.target.checked)}
        />
        {label}
      </label>
      {children && <p id={about} className="dim">{children}</p>}
    </div>
  );
}

function Playback() {
  const [playback, change] = usePart("playback");
  return (
    <>
      <Choice
        label="Usual quality"
        value={String(playback.quality)}
        options={QUALITIES.map((value) => ({ value: String(value), name: qualityName(value) }))}
        onChange={(text) =>
          change({ quality: QUALITIES.find((quality) => String(quality) === text) ?? "auto" })}
      />
      <Switch
        label="Play the next episode by itself"
        on={playback.autoplayNext}
        change={(autoplayNext) => change({ autoplayNext })}
      />
      <Switch
        label="Test links and torrents before playing"
        on={playback.testLinks}
        change={(testLinks) => change({ testLinks })}
      >
        Makes playing start faster and skips broken sources. The best links and torrents are
        contacted as soon as a title is open.
      </Switch>
      <Switch
        label="Use the graphics card to decode video"
        on={playback.hardwareDecoding}
        change={(hardwareDecoding) => change({ hardwareDecoding })}
      >
        Turn this off if the picture is broken or stays black.
      </Switch>
    </>
  );
}

function Languages() {
  const [languages, change] = usePart("languages");
  return (
    <>
      <LanguageList
        label="Audio, best first"
        add="Add an audio language"
        none="The video decides."
        value={languages.audio}
        onChange={(audio) => change({ audio })}
      />
      <Switch
        label="Show subtitles"
        on={languages.showSubtitles}
        change={(showSubtitles) => change({ showSubtitles })}
      />
      <LanguageList
        label="Subtitles, best first"
        add="Add a subtitle language"
        none="The video decides."
        value={languages.subtitles}
        onChange={(subtitles) => change({ subtitles })}
      />
    </>
  );
}

function Subtitles() {
  const client = useClient();
  const [style, change] = usePart("subtitleStyle");
  const size = useApp((s) => s.player.subtitleSize);
  const resize = (by: number) => void attempt(client.setSubtitleSize(size + by));
  return (
    <>
      <Choice
        label="Colour"
        value={style.yellow ? "yellow" : "white"}
        options={[...COLOURS]}
        onChange={(colour) => change({ yellow: colour === "yellow" })}
      />
      <Switch
        label="Dark box behind the text"
        on={style.boxed}
        change={(boxed) => change({ boxed })}
      />
      <div className="actions" role="group" aria-label="Size">
        <span>Size</span>
        <button type="button" disabled={size <= 50} onClick={() => resize(-SIZE_STEP)}>
          Smaller
        </button>
        <span role="status">{size}%</span>
        <button type="button" disabled={size >= 300} onClick={() => resize(SIZE_STEP)}>
          Larger
        </button>
      </div>
      <p className="dim">Subtitles that bring their own style keep it.</p>
    </>
  );
}

function Links() {
  const [settings, change] = useSettings();
  return (
    <Switch
      label="Open stremio:// links with this app"
      on={settings.openStremioLinks}
      change={(openStremioLinks) => change((now) => ({ ...now, openStremioLinks }))}
    >
      Addon pages in your browser use such links for their Install button. The app then shows what
      the addon offers and asks before it installs anything.
    </Switch>
  );
}

function Privacy({ clearedStarts }: { clearedStarts: () => void }) {
  const client = useClient();
  const [asking, setAsking] = useState<"history" | "everything" | null>(null);
  const [said, setSaid] = useState("");
  const [deleting, setDeleting] = useState(false);
  const close = () => setAsking(null);
  const run = async (work: Promise<void>, text: string) => {
    close();
    setSaid("");
    if (await attempt(work)) setSaid(text);
  };
  const deleteAll = async () => {
    close();
    setDeleting(true);
    setSaid("Deleting…");
    if (!(await attempt(client.deleteAllData()))) {
      setDeleting(false);
      setSaid("");
      return;
    }
    forgetPages();
    go("/");
  };
  return (
    <>
      <p>
        The app sends nothing to its makers. Addons learn which titles you open, because they are
        asked for them, and those that supply subtitles learn which video starts. They are only told
        what you do with it if you allow that on the Addons page.
      </p>
      <div className="actions">
        <button type="button" onClick={() => setAsking("history")}>Clear history</button>
        <button
          type="button"
          onClick={() =>
            void run(client.clearTimings().then(clearedStarts), "The start times are cleared.")}
        >
          Clear start times
        </button>
        <button type="button" disabled={deleting} onClick={() => setAsking("everything")}>
          Delete all data
        </button>
      </div>
      <p role="status">{said}</p>
      {asking === "history" && (
        <Confirm
          title="Clear history?"
          action="Clear history"
          confirm={() => void run(client.clearHistory(), "The history is cleared.")}
          close={close}
        >
          <p>
            The app forgets how far you watched and what is marked as watched, and stops what is
            playing. Your library stays.
          </p>
        </Confirm>
      )}
      {asking === "everything" && (
        <Confirm
          title="Delete all data?"
          action="Delete all data"
          confirm={() => void deleteAll()}
          close={close}
        >
          <p>
            This deletes all profiles, addons and their links, your library, positions and settings.
            It cannot be undone. To use an addon again you need its link. Files you exported stay.
          </p>
        </Confirm>
      )}
    </>
  );
}

function Diagnostics() {
  const client = useClient();
  const [starts, setStarts] = useState<RecentStart[] | null>(null);
  const [said, setSaid] = useState("");
  useEffect(() => {
    let here = true;
    void attempt(client.getRecentStarts().then((list) => here && setStarts(list)));
    return () => void (here = false);
  }, [client]);
  const exportLog = async () => {
    setSaid("");
    await attempt(client.exportLog().then((name) =>
      setSaid(`Saved as “${name}” in your Downloads folder.`)));
  };
  return (
    <>
      {starts?.length === 0 && <p>No starts yet. After you play something, this shows how long it took.</p>}
      {!!starts?.length && (
        <div className="scroller">
          <table>
            <caption>Recent starts</caption>
            <thead>
              <tr><th>When</th><th>Addon</th><th>Site</th><th>Until the picture</th><th>Tries</th></tr>
            </thead>
            <tbody>
              {starts.map((start, at) => (
                <tr key={at}>
                  <td>{new Date(start.atMs).toLocaleString(undefined, {
                    dateStyle: "medium", timeStyle: "short",
                  })}</td>
                  <td>{start.addonName}</td>
                  <td>{start.host}</td>
                  <td>{start.firstFrameMs === null
                    ? "No picture" : `${(start.firstFrameMs / 1000).toFixed(1)} s`}</td>
                  <td>{start.attempts}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="dim">
        The log helps to find a fault. It names addons and sites, but no titles, links or searches.
      </p>
      <button type="button" onClick={() => void exportLog()}>Export log</button>
      <p role="status">{said}</p>
    </>
  );
}

function About() {
  const client = useClient();
  const [settings, change] = useSettings();
  const update = useApp((s) => s.update);
  const [said, setSaid] = useState("");
  const checkNow = async () => {
    setSaid("");
    if (!(await attempt(client.checkForUpdate()))) return;
    const now = client.state().update;
    if (now.type === "none") setSaid("This is the newest version.");
    if (now.type === "available") setSaid(`Version ${now.version} is available.`);
  };
  const { version, playerVersion } = useApp((s) => s.about);
  return (
    <>
      <dl>
        <div><dt>Version</dt><dd>{version}</dd></div>
        <div><dt>Player</dt><dd>{playerVersion}</dd></div>
        <div><dt>Licence</dt><dd>GPL-3.0-or-later. You may use, study, share and change the app.</dd></div>
      </dl>
      <p><a href="#/notices">Licences of everything inside</a></p>
      <button
        type="button"
        onClick={() => void attempt(client.openLink({ type: "sourceCode" }))}
      >
        Source code
      </button>
      <Switch
        label="Look for new versions"
        on={settings.lookForUpdates}
        change={(lookForUpdates) => change((now) => ({ ...now, lookForUpdates }))}
      >
        The app asks GitHub once a day, and at every start while a new version waits. GitHub sees
        your IP address.
      </Switch>
      <button
        type="button"
        disabled={update.type === "checking"}
        onClick={() => void checkNow()}
      >
        Check now
      </button>
      <p role="status">{said}</p>
    </>
  );
}
