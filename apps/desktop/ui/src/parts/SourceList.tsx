import { useId, useMemo, useRef, useState } from "react";
import type { AddonProgress, StreamItem, StreamSession } from "@app/client";
import { facts, statusName } from "../format.ts";
import { currentPlace, go, paths, replace } from "../router.ts";
import { attempt, useApp, useClient } from "../state.ts";
import { Choice } from "./Choice.tsx";
import { Icon } from "./icons.tsx";
import { FilterDialog } from "./FilterDialog.tsx";
import { LinkDialog, type WebLink } from "./LinkDialog.tsx";
import { InstallLink } from "./Notice.tsx";
import { report } from "./report.ts";
import { TorrentNotice } from "./TorrentNotice.tsx";

const SORTS = {
  recommended: "Recommended", quality: "Quality", size: "Size", addon: "Addon",
} as const;
type Sort = keyof typeof SORTS;

const compare: Record<Sort, (a: StreamItem, b: StreamItem) => number> = {
  recommended: () => 0,
  quality: (a, b) => (b.resolution ?? 0) - (a.resolution ?? 0),
  size: (a, b) => (b.sizeBytes ?? 0) - (a.sizeBytes ?? 0),
  addon: (a, b) => (a.addonNames[0] ?? "").localeCompare(b.addonNames[0] ?? ""),
};

/** Leaving YouTube's page always leads back to the title. */
export function watchOnYouTube(id: string, name: string) {
  const path = paths.youtube(id, name);
  if (currentPlace().route.page === "player") replace(path);
  else go(path);
}

export function SourceList({ session, name, play }: {
  session: StreamSession;
  /** Of the title. */
  name: string;
  play: (streamId: string) => void;
}) {
  const client = useClient();
  const failures = useApp((s) => s.player.failures);
  const playing = useApp((s) => s.player.streamId);
  const [sort, setSort] = useState<Sort>("recommended");
  const [from, setFrom] = useState("");
  const [showHidden, setShowHidden] = useState(false);
  const [filtering, setFiltering] = useState(false);
  const [link, setLink] = useState<WebLink | null>(null);
  const asksFirst = useApp((s) => s.settings.torrents.useTorrents === "ask");
  /** The last source tested by hand, whose result is read out. */
  const [tested, setTested] = useState<string | null>(null);
  const [accepting, setAccepting] = useState<string | null>(null);
  const list = useRef<HTMLUListElement>(null);

  const all = useMemo(() => {
    const chosen = session.streams.filter(
      (item) => (showHidden || !item.hiddenBy) && (!from || item.addonNames.includes(from)),
    );
    return sort === "recommended" ? chosen : [...chosen].sort(compare[sort]);
  }, [session, sort, from, showHidden]);

  // From when the pointer or focus enters the list until it leaves this part of the page,
  // the order stays as it was.
  const [inside, setInside] = useState({ pointer: false, focus: false });
  const held = inside.pointer || inside.focus;
  const choices = `${session.sessionId}/${sort}/${from}/${showHidden}`;
  const [frozen, setFrozen] = useState<{ ids: string[]; choices: string } | null>(null);
  const isFrozen = held && frozen?.choices === choices;
  if (held && !isFrozen) setFrozen({ ids: all.map((item) => item.streamId), choices });
  if (!held && frozen) setFrozen(null);

  const known = new Map(session.streams.map((item) => [item.streamId, item]));
  const shown = isFrozen
    ? frozen.ids.flatMap((id) => known.get(id) ?? [])
    : all;
  const waiting = all.length - shown.filter((item) => all.includes(item)).length;
  const showNew = () => {
    setFrozen({ ids: all.map((item) => item.streamId), choices });
    list.current?.focus();
  };
  /** Someone who asks for more wants to see it at once. */
  const ask = (request: Promise<void>) => {
    setInside({ pointer: false, focus: false });
    void attempt(request);
  };

  const test = (streamId: string) => {
    setTested(streamId);
    void attempt(client.testSource(session.sessionId, streamId));
  };
  const result = tested ? known.get(tested) : undefined;

  const addonNames = [...new Set(session.streams.flatMap((item) => item.addonNames))].sort();
  return (
    <section
      className="sources"
      aria-label="Sources for this title"
      onPointerLeave={() => setInside((now) => ({ ...now, pointer: false }))}
      onBlur={(event) => {
        if (event.currentTarget.contains(event.relatedTarget)) return;
        setInside((now) => ({ ...now, focus: false }));
      }}
    >
      <header>
        <h2>Sources</h2>
        <div className="actions">
          <button type="button" className="quiet" onClick={() => setFiltering(true)}>Filters</button>
          <CopyReport session={session} />
        </div>
        <Choice
          label="Sort"
          value={sort}
          options={Object.entries(SORTS).map(([value, name]) => ({ value: value as Sort, name }))}
          onChange={setSort}
        />
        <Choice
          label="From"
          value={from}
          options={[{ value: "", name: "All addons" },
            ...addonNames.map((name) => ({ value: name, name }))]}
          onChange={setFrom}
        />
      </header>
      {session.addons.length > 0 && (
        <Asked
          session={session}
          retry={(installId) => ask(client.retryAddon(session.sessionId, installId))}
        />
      )}
      <div className="status" role="status">
        {waiting > 0 ? (
          <button type="button" className="primary" onClick={showNew}>
            Show {waiting} new {waiting === 1 ? "source" : "sources"}
          </button>
        ) : (
          <Status
            session={session}
            showHidden={showHidden ? undefined : () => setShowHidden(true)}
            editFilters={() => setFiltering(true)}
            loadRest={() => ask(client.loadRemaining(session.sessionId))}
          />
        )}
      </div>
      <ul
        className="list"
        aria-label="Sources"
        ref={list}
        tabIndex={-1}
        onPointerEnter={() => setInside((now) => ({ ...now, pointer: true }))}
        onFocus={() => setInside((now) => ({ ...now, focus: true }))}
      >
        {shown.map((item) => (
          <Source
            key={item.streamId}
            item={item}
            failure={failures.find((f) => f.streamId === item.streamId)?.message}
            picked={item.streamId === session.pickedStreamId}
            playing={item.streamId === playing}
            test={() => (item.kind === "torrent" && asksFirst
              ? setAccepting(item.streamId) : test(item.streamId))}
            choose={() => {
              const { streamId, youtubeId, destination } = item;
              if (youtubeId) return watchOnYouTube(youtubeId, name);
              if (!destination) return play(streamId);
              const { sessionId } = session;
              setLink({ target: { type: "stream", sessionId, streamId }, site: destination });
            }}
          />
        ))}
      </ul>
      <p className="hidden" role="status">
        {result && `${result.name ?? "This source"}: ${statusName(result)}`}
      </p>
      {accepting && (
        <TorrentNotice
          cancel={() => setAccepting(null)}
          answered={(accept) => {
            setAccepting(null);
            if (accept) test(accepting);
          }}
        />
      )}
      {filtering && <FilterDialog session={session} close={() => setFiltering(false)} />}
      {link && <LinkDialog link={link} close={() => setLink(null)} />}
    </section>
  );
}

/** One line at most, so that the list below never moves. */
function Status({ session, showHidden, editFilters, loadRest }: {
  session: StreamSession;
  showHidden?: () => void;
  editFilters: () => void;
  loadRest: () => void;
}) {
  const { addons, streams, hiddenCount, phase } = session;
  const hidden = hiddenCount > 0 && showHidden && (
    <button type="button" onClick={showHidden}>Show {hiddenCount} hidden</button>
  );
  if (!addons.length && !streams.length) {
    return <><span>None of your addons offer sources.</span><InstallLink /></>;
  }
  if (phase === "fetching") return <><span>Finding sources</span>{hidden}</>;
  if (streams.length && hiddenCount === streams.length && showHidden) {
    return (
      <>
        <span>All {hiddenCount} sources are hidden.</span>
        {hidden}
        <button type="button" onClick={editFilters}>Edit filters</button>
      </>
    );
  }
  if (phase === "enough") {
    return (
      <>
        <span>Enough good sources found.</span>
        <button type="button" onClick={loadRest}>Load the rest</button>
        {hidden}
      </>
    );
  }
  if (streams.length) return <><span>{streams.length} found</span>{hidden}</>;
  if (addons.every((a) => a.status === "unsupported")) {
    return <span>None of your addons cover this title.</span>;
  }
  if (addons.every((a) => a.status === "error" || a.status === "timeout" || a.status === "unsupported")) {
    return <span>No addon could be asked.</span>;
  }
  return <span>No sources found.</span>;
}

const hasFailed = ({ status }: AddonProgress) => status === "error" || status === "timeout";
const saidBy = (addon: AddonProgress) =>
  addon.message || WORDS[addon.status] || `${addon.count} found`;

/** What the addons answered, in one line that opens. */
function Asked({ session: { addons, streams, phase }, retry }: {
  session: StreamSession;
  retry: (installId: string) => void;
}) {
  const id = useId();
  const [chosen, setOpen] = useState<boolean | null>(null);
  const waiting = addons.filter((addon) => addon.status === "waiting").length;
  const failed = addons.filter(hasFailed);
  // Opening by itself would move the sources below, so it only does so without any.
  const open = chosen ?? (phase !== "fetching" && !streams.length && failed.length > 0);
  const only = failed.length === 1 ? failed[0] : undefined;
  let text = `${counted(addons.length)} asked`;
  if (waiting) text = `Waiting for ${counted(waiting)}`;
  if (failed.length > 1) text = `${failed.length} of ${counted(addons.length)} failed`;
  if (only) text = `${only.name}: ${saidBy(only)}`;
  return (
    <div>
      <div className="asked">
        <button
          type="button"
          className={failed.length ? "quiet bad" : "quiet dim"}
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen(!open)}
        >
          <span title={text}>{text}</span>
          <Icon name="open" />
        </button>
        {only && !open && (
          <button
            type="button"
            aria-label={`Retry ${only.name}`}
            onClick={() => retry(only.installId)}
          >
            Retry
          </button>
        )}
      </div>
      <ul className="progress" id={id} aria-label="Addons asked" hidden={!open}>
        {addons.map((addon) => (
          <Progress key={addon.installId} addon={addon} retry={() => retry(addon.installId)} />
        ))}
      </ul>
    </div>
  );
}

const counted = (addons: number) => (addons === 1 ? "1 addon" : `${addons} addons`);

const WORDS: Record<AddonProgress["status"], string> = {
  waiting: "Waiting", done: "", empty: "Nothing found", timeout: "Too slow", error: "Failed",
  skipped: "Not needed", unsupported: "Does not cover this title",
};

function Progress({ addon, retry }: { addon: AddonProgress; retry: () => void }) {
  const failed = hasFailed(addon);
  const text = saidBy(addon);
  return (
    <li className={failed ? "bad" : undefined}>
      <span className="addon">{addon.name}</span>
      <span className="said" title={text}>{text}</span>
      {failed && (
        <button type="button" aria-label={`Retry ${addon.name}`} onClick={retry}>Retry</button>
      )}
      {!failed && addon.elapsedMs !== null && (
        <span className="dim">{(addon.elapsedMs / 1000).toFixed(1)} s</span>
      )}
    </li>
  );
}

const TONE: Partial<Record<StreamItem["status"], string>> = { fast: "good", dead: "bad" };

/** One row: play it, or open it for everything the addon says about it. */
function Source({ item, failure, picked, playing, test, choose }: {
  item: StreamItem;
  failure?: string;
  picked: boolean;
  playing: boolean;
  test: () => void;
  choose: () => void;
}) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const testing = item.status === "testing";
  const testable = item.kind === "direct" || item.kind === "torrent";
  const name = item.name ?? "this source";
  // Facts and reasons can change while someone is about to click, so each has one line.
  const row = (
    <>
      <span className="facts">
        {facts(item).map((fact, n) => <span key={n}>{fact}</span>)}
        {!facts(item).length && <span>{item.name ?? item.filename ?? "Nothing known"}</span>}
      </span>
      <span className="why dim">
        {failure && <span className="bad">Did not play: {failure}</span>}
        {testable && <span className={TONE[item.status]}>{statusName(item)}</span>}
        {item.labelledCached && <span className="good">Ready at its host</span>}
        {[playing ? "Playing now" : picked && "Best pick",
          item.youtubeId && "Plays on YouTube",
          item.destination && `Opens ${item.destination} in your browser`, ...item.reasons.slice(1),
          `From ${item.addonNames.join(", ")}`]
          .filter(Boolean).map((text, n) => <span key={n}>{text}</span>)}
      </span>
      {item.hiddenBy && <span className="bad">Hidden by: {item.hiddenBy}</span>}
      {item.unsupportedReason && <span className="bad">{item.unsupportedReason}</span>}
    </>
  );
  const more = (
    <>
      {item.name && <p className="name">{item.name}</p>}
      {item.description && <p className="text">{item.description}</p>}
      {item.filename && item.filename !== item.name && <p className="text">{item.filename}</p>}
      {failure && <p className="bad">Did not play: {failure}</p>}
    </>
  );
  if (item.unsupportedReason) {
    return <li className="source unplayable"><div className="row-text">{row}{more}</div></li>;
  }
  return (
    <li className={playing ? "source now-playing" : "source"}>
      <button
        type="button"
        className="icon quiet start"
        data-focus={item.streamId}
        aria-label={`${item.destination ? "Open" : "Play"} ${name}`}
        title={item.destination ? "Open" : "Play"}
        onClick={choose}
      >
        <Icon name="play" />
      </button>
      <button
        type="button"
        className="row-text quiet"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        {row}
        <Icon name="open" />
      </button>
      <div className="more" id={id} hidden={!open}>
        {more}
        {testable && (
          <button
            type="button"
            aria-label={`Test ${name}`}
            // Not `disabled`, which would lose the focus.
            aria-disabled={testing}
            onClick={() => !testing && test()}
          >
            Test
          </button>
        )}
      </div>
    </li>
  );
}

function CopyReport({ session }: { session: StreamSession }) {
  const client = useClient();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    const text = report(client.state(), session);
    if (!(await attempt(navigator.clipboard.writeText(text)))) return;
    setCopied(true);
    setTimeout(() => setCopied(false), 3000);
  };
  return (
    <button type="button" className="quiet" onClick={() => void copy()}>
      {copied ? "Copied" : "Copy report"}
    </button>
  );
}
