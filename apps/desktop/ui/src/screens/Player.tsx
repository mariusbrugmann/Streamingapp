import {
  useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode,
} from "react";
import type { PlayerPhase, PlayerSnapshot, Track } from "@app/client";
import { Icon } from "../parts/icons.tsx";
import { Menu } from "../parts/Menu.tsx";
import { QualityMenu } from "../parts/QualityMenu.tsx";
import { Scrubber, useSeek } from "../parts/Scrubber.tsx";
import { SourceList } from "../parts/SourceList.tsx";
import { SubtitleMenu } from "../parts/SubtitleMenu.tsx";
import { TorrentNotice } from "../parts/TorrentNotice.tsx";
import { activityName, delayName, peersName, trackName } from "../format.ts";
import { currentPlace, goBackTo, paths } from "../router.ts";
import { attempt, useApp, useClient } from "../state.ts";

const HIDE_AFTER_MS = 3000;
const NOTICE_MS = 8000;
const NEWS_MS = 2000;
/** The app allows no more, and nobody needs it. */
const MOST_DELAY_MS = 60_000;
const STEP_MS = 10_000;
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2];

/** Phases in which there can be a picture. */
const WITH_VIDEO: PlayerPhase[] = ["playing", "paused", "buffering"];
/** Something was playing, and a source may be opened again. The controls stay meanwhile. */
const CHANGING: PlayerPhase[] = ["switching", "reconnecting"];

export function Player() {
  const client = useClient();
  const player = useApp((s) => s.player);
  const fullscreen = useApp((s) => s.fullscreen);
  const video = CHANGING.includes(player.phase)
    || (WITH_VIDEO.includes(player.phase) && player.timing?.firstFrameMs != null);

  // The video is behind the page, so the page has to let it through.
  useLayoutEffect(() => {
    document.documentElement.classList.toggle("video", video);
    return () => document.documentElement.classList.remove("video");
  }, [video]);

  useEffect(() => () => {
    // However the player was left, nothing goes on playing unseen.
    void attempt(client.stop());
    if (client.state().fullscreen) void attempt(client.setFullscreen(false));
  }, [client]);

  /** The title's own page, showing the episode that played last. */
  const leave = useLeave(player);

  useLayoutEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (fullscreen) void attempt(client.setFullscreen(false));
      else leave();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [client, fullscreen, leave]);

  return (
    <div className="player">
      {video ? <Playing player={player} leave={leave} /> : <Before player={player} leave={leave} />}
      <Countdown player={player} />
      {player.torrentNotice && (
        // Without a picture there is nothing to stay for.
        <TorrentNotice
          cancel={video ? () => void attempt(client.dismissTorrentNotice()) : leave}
        />
      )}
    </div>
  );
}

function useLeave({ title }: PlayerSnapshot): () => void {
  const last = useRef(title);
  const first = useRef(title?.videoId);
  if (title) last.current = title;
  first.current ??= title?.videoId;
  return useCallback(() => {
    if (!last.current) return goBackTo("/");
    const { metaKind, metaId, videoId } = last.current;
    const page = paths.title(metaKind, metaId);
    const { from } = currentPlace();
    const near = from === page || from?.startsWith(`${page}/`) ? from : null;
    // The page it was started from is right unless another episode followed.
    const same = near && videoId === first.current;
    goBackTo(same ? near : paths.title(metaKind, metaId, videoId), near);
  }, []);
}

/** Everything that is shown without a picture. */
function Before({ player, leave }: { player: PlayerSnapshot; leave: () => void }) {
  const client = useClient();
  const { phase, title, failures, next } = player;
  const [late, setLate] = useState(false);
  useEffect(() => {
    // Pressing Play and the first news about it are a moment apart.
    const wait = setTimeout(() => setLate(true), 1000);
    return () => clearTimeout(wait);
  }, []);
  if (phase === "idle") {
    return late && (
      <Middle heading="Nothing is playing">
        <a className="button primary" href="#/">Go to Home</a>
      </Middle>
    );
  }

  const cancel = <button type="button" onClick={leave}>Cancel</button>;
  const back = <button type="button" onClick={leave}>Back to sources</button>;
  const about = title && (
    <>
      <h1>{title.name}</h1>
      {title.label && <p>{title.label}</p>}
    </>
  );
  let body: ReactNode;
  if (phase === "failed") {
    const offered = player.offeredStreamId !== null;
    const chosen = player.chosenByUser;
    body = (
      <>
        <h2>{chosen ? "The source you chose did not play" : "No source could be played"}</h2>
        {failures.length === 0 && <p>{player.error?.message}</p>}
        <ul className="reasons">
          {failures.map((failure, n) => <li key={n}>{failure.message}</li>)}
        </ul>
        <div className="actions">
          {offered && (
            <button
              type="button"
              className="primary"
              onClick={() => void attempt(client.tryNext())}
            >
              {chosen ? "Try the next one" : "Try again"}
            </button>
          )}
          {back}
        </div>
      </>
    );
  } else if (phase === "ended") {
    body = (
      <>
        <h2>The end</h2>
        {next && <p>Next is {next.label}</p>}
        <div className="actions">
          {next && (
            <button
              type="button"
              className="primary"
              onClick={() => void attempt(client.playNext())}
            >
              Play next episode
            </button>
          )}
          <button type="button" onClick={leave}>Back to the title</button>
        </div>
      </>
    );
  } else {
    const again = phase === "fallback";
    body = (
      <>
        <div role="status">
          <h2>
            {again ? "Trying another source"
              : phase === "choosing" ? "Finding the best source" : "Opening the video"}
          </h2>
          {again && <p>Attempt {player.attempt} of {player.maxAttempts}</p>}
          {player.torrent && player.torrent.peers > 0 && <p className="hidden">Peers found</p>}
        </div>
        {player.torrent && <p className="dim">{peersName(player.torrent)}</p>}
        <div className="actions">{cancel}</div>
      </>
    );
  }
  return (
    <>
      {title?.artwork && (
        <img
          className="backdrop"
          src={title.artwork}
          alt=""
          referrerPolicy="no-referrer"
          onError={(event) => (event.currentTarget.hidden = true)}
        />
      )}
      <div className="middle">{about}{body}</div>
    </>
  );
}

function Middle({ heading, children }: { heading: string; children: ReactNode }) {
  return <div className="middle"><h1>{heading}</h1>{children}</div>;
}

function Countdown({ player: { next } }: { player: PlayerSnapshot }) {
  const client = useClient();
  if (!next || (next.startsInMs === null && !next.offered)) return null;
  return (
    <section className="countdown" aria-label="Next episode">
      <h2>
        {next.startsInMs === null ? "Next episode"
          : `Next episode in ${Math.ceil(next.startsInMs / 1000)} s`}
      </h2>
      <p>{next.label}</p>
      <div className="actions">
        <button
          type="button"
          className="primary"
          onClick={() => void attempt(client.playNext())}
        >
          Play now
        </button>
        <button type="button" onClick={() => void attempt(client.cancelNext())}>
          {next.offered ? "Watch credits" : "Stay here"}
        </button>
      </div>
    </section>
  );
}

function Playing({ player, leave }: { player: PlayerSnapshot; leave: () => void }) {
  const client = useClient();
  const fullscreen = useApp((s) => s.fullscreen);
  const session = useApp((s) => (player.sessionId ? s.sessions[player.sessionId] : undefined));
  const [menuOpen, setMenuOpen] = useState(false);
  const [sourcesOpen, setSourcesOpen] = useState(false);
  const [held, setHeld] = useState(false);
  const surface = useRef<HTMLDivElement>(null);
  const { phase, paused, muted, title, next, previous } = player;
  const durationMs = useLength(player);

  const busy = menuOpen || sourcesOpen || held || paused || phase !== "playing";
  const awake = useAwake();
  const visible = awake || busy;

  const video = `${player.sessionId}/${player.streamId}`;
  const { positionMs, seek } = useSeek(player.positionMs, video, (ms) =>
    void attempt(client.seek(ms)));
  const step = (by: number) =>
    seek(Math.max(0, Math.min(positionMs + by, durationMs ?? Infinity)));

  const { volume, setVolume } = useVolume(player.volume, (percent) =>
    void attempt(client.setVolume(percent)));

  const [isPaused, setPaused] = useAsked(paused, (on) => void attempt(client.setPaused(on)));
  const [delayMs, setDelay] = useAsked(player.subtitleDelayMs, (ms) =>
    void attempt(client.setSubtitleDelay(ms)));
  const [size, setSize] = useAsked(player.subtitleSize, (percent) =>
    void attempt(client.setSubtitleSize(percent)));
  const shift = (by?: number) => setDelay(by === undefined ? 0
    : Math.max(-MOST_DELAY_MS, Math.min(MOST_DELAY_MS, delayMs() + by)));
  /** Only what the user picked is worth a message when it fails. */
  const [pickedTrack, setPickedTrack] = useState<string | null>(null);
  const news = useSubtitleNews(player.subtitleDelayMs,
    player.subtitleTracks.find((track) => track.id === pickedTrack));

  const actions = {
    pause: () => setPaused(!isPaused()),
    earlier: () => shift(-100),
    later: () => shift(100),
    back: () => step(-STEP_MS),
    ahead: () => step(STEP_MS),
    louder: () => setVolume(volume + 5),
    quieter: () => setVolume(volume - 5),
    mute: () => void attempt(client.setMuted(!muted)),
    fullscreen: () => void attempt(client.setFullscreen(!fullscreen)),
    next: () => next && void attempt(client.playNext()),
  };
  useKeys(actions, sourcesOpen ? () => setSourcesOpen(false) : null);

  // The pointer belongs to the whole page, which also covers the video.
  useLayoutEffect(() => {
    document.documentElement.classList.toggle("no-pointer", !visible);
    return () => document.documentElement.classList.remove("no-pointer");
  }, [visible]);

  const focusPage = () => surface.current?.closest("main")?.focus();
  return (
    <div
      className={visible ? "overlay" : "overlay asleep"}
      onFocus={(event) => setHeld(event.target.matches(":focus-visible"))}
      onBlur={() => setHeld(false)}
      onClick={(event) => {
        // After a click on a button, keys should go to the player again.
        const button = (event.target as Element).closest("button");
        if (event.detail > 0 && button && !button.closest(".sources")) focusPage();
      }}
    >
      <div ref={surface} className="surface" onDoubleClick={actions.fullscreen} />
      <header className="bar">
        <button type="button" className="icon quiet" aria-label="Back" title="Back" onClick={leave}>
          <Icon name="left" />
        </button>
        <div>
          <h1>{title?.name}</h1>
          {title?.label && <p>{title.label}</p>}
        </div>
      </header>
      <Status player={player} news={news} />
      {sourcesOpen && session && (
        <div className="side">
          <div className="actions">
            {player.timing?.firstFrameMs != null && (
              <span className="dim">
                Started in {(player.timing.firstFrameMs / 1000).toFixed(1)} s
              </span>
            )}
            {player.torrent && <span className="dim">{activityName(player.torrent)}</span>}
            <button
              type="button"
              className="icon quiet"
              aria-label="Close"
              title="Close"
              onClick={() => setSourcesOpen(false)}
            >
              <Icon name="close" />
            </button>
          </div>
          <SourceList
            session={session}
            name={player.title?.name ?? ""}
            play={(streamId) => {
              setSourcesOpen(false);
              focusPage();
              void attempt(client.playStream(session.sessionId, streamId));
            }}
          />
        </div>
      )}
      <footer className="bar">
        <Scrubber
          positionMs={positionMs}
          durationMs={durationMs}
          bufferedMs={player.bufferedMs}
          seek={seek}
        />
        <div className="buttons">
          {previous && (
            <Button name="Previous episode" icon="previous"
              press={() => void attempt(client.playPrevious())} />
          )}
          <Button name="Back 10 seconds" icon="back" press={actions.back} />
          <Button
            name={paused ? "Play" : "Pause"}
            icon={paused ? "play" : "pause"}
            press={actions.pause}
            main
          />
          <Button name="Ahead 10 seconds" icon="ahead" press={actions.ahead} />
          {next && <Button name="Next episode" icon="next" press={actions.next} />}
          <Button
            name={muted ? "Turn sound on" : "Mute"}
            icon={muted ? "muted" : "sound"}
            press={actions.mute}
          />
          <Volume volume={volume} set={setVolume} />
          <div className="end">
            <QualityMenu
              quality={player.quality}
              options={player.qualities}
              choose={(quality) => void attempt(client.setQuality(quality))}
              onOpen={setMenuOpen}
            />
            {player.audioTracks.length > 1 && (
              <Menu
                label="Audio"
                value={trackName(player.audioTracks.find((t) => t.selected))}
                groups={[{ items: player.audioTracks.map((track) => ({
                  key: track.id, name: trackName(track), chosen: track.selected,
                })) }]}
                choose={(id) => void attempt(client.selectAudio(id))}
                onOpen={setMenuOpen}
              />
            )}
            <SubtitleMenu
              tracks={player.subtitleTracks}
              delayMs={player.subtitleDelayMs}
              size={player.subtitleSize}
              select={(id) => {
                setPickedTrack(id);
                void attempt(client.selectSubtitle(id));
              }}
              shift={shift}
              resize={(by) => setSize(Math.max(50, Math.min(300, size() + by)))}
              openFile={(file) => void attempt(client.addSubtitleFile(file))}
              onOpen={setMenuOpen}
            />
            <Menu
              label="Speed"
              value={`${player.speed}×`}
              groups={[{ items: SPEEDS.map((speed) => ({
                key: String(speed), name: `${speed}×`, chosen: speed === player.speed,
              })) }]}
              choose={(speed) => void attempt(client.setSpeed(Number(speed)))}
              onOpen={setMenuOpen}
            />
            {session && (
              <button
                type="button"
                className="quiet"
                aria-expanded={sourcesOpen}
                onClick={() => setSourcesOpen(!sourcesOpen)}
              >
                Sources
              </button>
            )}
            <Button
              name={fullscreen ? "Leave fullscreen" : "Fullscreen"}
              icon={fullscreen ? "window" : "fullscreen"}
              press={actions.fullscreen}
            />
          </div>
        </div>
      </footer>
    </div>
  );
}

/** The length is unknown while a source opens. Another source is about as long. */
function useLength({ sessionId, durationMs }: PlayerSnapshot): number | null {
  const last = useRef({ sessionId, durationMs });
  if (durationMs !== null || last.current.sessionId !== sessionId) {
    last.current = { sessionId, durationMs };
  }
  return last.current.durationMs;
}

function Button({ name, icon, press, main }: {
  name: string;
  icon: Parameters<typeof Icon>[0]["name"];
  press: () => void;
  /** Stands out from the others. */
  main?: boolean;
}) {
  return (
    <button
      type="button"
      className={main ? "icon primary" : "icon quiet"}
      aria-label={name}
      title={name}
      onClick={press}
    >
      <Icon name={icon} />
    </button>
  );
}

/** What was asked for last, as long as reports can still be about something earlier. */
function useAsked<T>(reported: T, ask: (value: T) => void): [() => T, (value: T) => void] {
  const last = useRef<{ value: T; until: number } | null>(null);
  return [
    () => (last.current && last.current.until > Date.now() ? last.current.value : reported),
    (value) => {
      last.current = { value, until: Date.now() + 1000 };
      ask(value);
    },
  ];
}

/** News about subtitles that would otherwise go unseen, for a short time. */
function useSubtitleNews(delayMs: number, chosen: Track | undefined): string {
  const [news, setNews] = useState("");
  const known = useRef(delayMs);
  const failed = chosen?.state === "failed";
  useEffect(() => {
    if (known.current !== delayMs) setNews(`Subtitles ${delayName(delayMs).replace("In", "in")}`);
    known.current = delayMs;
  }, [delayMs]);
  useEffect(() => {
    if (failed) setNews("These subtitles could not be loaded.");
  }, [failed, chosen?.id]);
  useEffect(() => {
    const wait = setTimeout(() => setNews(""), failed ? NOTICE_MS : NEWS_MS);
    return () => clearTimeout(wait);
  }, [news, failed]);
  return news;
}

/** What is going on, for as long as it goes on. */
function Status({ player: { phase, timing, bufferingPercent, notice }, news }: {
  player: PlayerSnapshot;
  news: string;
}) {
  const [old, setOld] = useState<string | null>(null);
  useEffect(() => {
    setOld(null);
    if (!notice) return;
    const wait = setTimeout(() => setOld(notice), NOTICE_MS);
    return () => clearTimeout(wait);
  }, [notice]);
  let text = news || (notice && notice !== old ? notice : "");
  if (phase === "switching") {
    text = timing?.firstFrameMs == null ? "Changing source"
      : "Changing source. This one plays until the new one is ready.";
  }
  if (phase === "reconnecting") text = "Connection lost. Reconnecting";
  if (phase === "buffering") {
    text = bufferingPercent === null ? "Loading" : `Loading ${bufferingPercent}%`;
  }
  return <div className="now" role="status">{text && <p>{text}</p>}</div>;
}

/** The chosen volume, as long as reports can still be about an earlier one. */
function useVolume(reported: number, set: (percent: number) => void) {
  const [chosen, setChosen] = useState<number | null>(null);
  useEffect(() => {
    if (chosen === null) return;
    const wait = setTimeout(() => setChosen(null), 1000);
    return () => clearTimeout(wait);
  }, [chosen]);
  return {
    volume: chosen ?? reported,
    setVolume(percent: number) {
      const next = Math.min(100, Math.max(0, percent));
      setChosen(next);
      set(next);
    },
  };
}

function Volume({ volume, set }: { volume: number; set: (percent: number) => void }) {
  return (
    <input
      type="range"
      aria-label="Volume"
      min={0}
      max={100}
      value={volume}
      onChange={(event) => set(Number(event.target.value))}
    />
  );
}

/** True until nobody has touched anything for a while. */
function useAwake(): boolean {
  const [awake, setAwake] = useState(true);
  useEffect(() => {
    let wait = 0;
    const wake = () => {
      setAwake(true);
      clearTimeout(wait);
      wait = window.setTimeout(() => setAwake(false), HIDE_AFTER_MS);
    };
    wake();
    const events = ["pointermove", "pointerdown", "keydown"];
    for (const event of events) addEventListener(event, wake);
    return () => {
      clearTimeout(wait);
      for (const event of events) removeEventListener(event, wake);
    };
  }, []);
  return awake;
}

type Actions = Record<
  "pause" | "back" | "ahead" | "louder" | "quieter" | "mute" | "fullscreen" | "next"
  | "earlier" | "later", () => void
>;

const KEYS: Record<string, keyof Actions> = {
  " ": "pause", k: "pause", arrowleft: "back", arrowright: "ahead", arrowup: "louder",
  arrowdown: "quieter", m: "mute", f: "fullscreen", n: "next",
  z: "earlier", x: "later",
};
const REPEATS = ["back", "ahead", "louder", "quieter", "earlier", "later"];

function useKeys(actions: Actions, closePanel: (() => void) | null) {
  const latest = useRef({ actions, closePanel });
  latest.current = { actions, closePanel };
  // Before the controls are painted, so that not even the first key is missed.
  useLayoutEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const { actions, closePanel } = latest.current;
      const at = event.target as Element;
      if (at.closest('[role="menu"], dialog')) return;
      if (event.key === "Escape" && closePanel) {
        event.preventDefault();
        return closePanel();
      }
      if (event.ctrlKey || event.altKey || event.metaKey) return;
      const action = KEYS[event.key.toLowerCase()];
      if (!action || at.matches("select, textarea, input:not([type=range])")) return;
      if (event.key === " " && at.closest("button, a")) return;
      if (event.key.startsWith("Arrow") && at.matches("input")) return;
      event.preventDefault();
      if (!event.repeat || REPEATS.includes(action)) actions[action]();
    };
    // Before the listener that leaves the player, which skips keys already used here.
    addEventListener("keydown", onKey, { capture: true });
    return () => removeEventListener("keydown", onKey, { capture: true });
  }, []);
}
