import { useCallback, useEffect, useState } from "react";
import {
  titleKey, toAppError, type Meta, type Quality, type StreamSession, type TitleName,
  type TitleState, type Video,
} from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { LinkDialog, type WebLink } from "../parts/LinkDialog.tsx";
import { Failure } from "../parts/Notice.tsx";
import { SourceList, watchOnYouTube } from "../parts/SourceList.tsx";
import { WatchBar, WatchNote } from "../parts/Watch.tsx";
import { clock, dayName, qualityName, releaseDay } from "../format.ts";
import { go, paths, replace } from "../router.ts";
import { attempt, closeTitle, knownPreview, openTitle, useApp, useClient, useKept } from "../state.ts";

type Details = { meta: Meta | null; error: string | null };

export function Detail({ kind, id, videoId }: {
  kind: string;
  id: string;
  videoId: string | null;
}) {
  const client = useClient();
  // Another profile may have other addons to ask.
  const profile = useApp((s) => s.profiles.find((p) => p.active)?.id);
  const [details, setDetails] = useKept<Details>(`details/${profile}`, { meta: null, error: null });
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [sourceError, setSourceError] = useState<string | null>(null);
  const { meta, error } = details;
  const artwork = meta?.background;
  const [broken, setBroken] = useState<string | null>(null);
  // An addon can be gone while its titles are still saved.
  const saved = useApp((s) => [...s.library, ...s.continueWatching].find(
    (item) => item.meta.kind === kind && item.meta.id === id)?.meta);
  const about = meta ?? knownPreview(kind, id) ?? saved;
  const name = about?.name ?? "";
  const session = useApp((s) => (sessionId ? s.sessions[sessionId] : undefined));
  const state = useApp((s) => s.titles[titleKey(kind, id)]);
  useEffect(() => void attempt(client.getTitleState(kind, id)), [client, kind, id]);

  const loadDetails = useCallback(() => {
    setDetails({ meta: null, error: null });
    client.getMeta(kind, id).then(
      (found) => setDetails({ meta: found, error: null }),
      (e: unknown) => setDetails({ meta: null, error: toAppError(e).message }),
    );
  }, [client, kind, id, setDetails]);
  const settled = !!meta || !!error;
  useEffect(() => {
    if (!settled) loadDetails();
    // Only when the page opens. Later requests come from the button.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const retryDetails = () => {
    // They may name another episode, so the sources have to be found again.
    closeTitle(client);
    setSessionId(null);
    loadDetails();
  };

  // Sources come second, because the details say which episode comes first.
  const loadSources = useCallback(() => {
    let current = true;
    setSourceError(null);
    openTitle(client, kind, id, videoId, name || id).then(
      (opened) => current && setSessionId(opened),
      (e: unknown) => current && setSourceError(toAppError(e).message),
    );
    return () => void (current = false);
    // The name is only a stand-in, so a better one is no reason to ask again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client, kind, id, videoId]);
  useEffect(() => (settled ? loadSources() : undefined), [settled, loadSources]);

  const play = async (start: Promise<void>) => {
    if (await attempt(start)) go("/player");
  };
  const video = meta?.videos.find((v) => v.id === (session?.videoId ?? videoId));
  const chooseVideo = (next: string) => {
    if (next !== video?.id) replace(paths.title(kind, id, next));
  };

  const watch = session ? state?.videos[session.videoId] : undefined;
  const mark = (videoIds: string[], watched: boolean) => {
    const title = { metaKind: kind, metaId: id, name: name || id };
    void attempt(client.setWatched(title, videoIds, watched));
  };

  return (
    <div className="detail">
      <div className="about">
        {/* Its place is kept until the details are there, or Play would move under the pointer. */}
        {(!settled || (artwork && artwork !== broken)) && (
          <div className="artwork">
            {artwork && (
              <img
                src={artwork}
                alt=""
                referrerPolicy="no-referrer"
                onError={() => setBroken(artwork)}
              />
            )}
          </div>
        )}
        <h1>{name || (settled ? "Unknown title" : "Loading")}</h1>
        {about && (
          <p className="line dim">
            {[about.releaseInfo, meta?.runtime, about.imdbRating && `IMDb ${about.imdbRating}`,
              about.genres.join(", ")]
              .filter(Boolean).map((text, n) => <span key={n}>{text}</span>)}
          </p>
        )}
        <Play
          session={session}
          video={meta && meta.videos.length > 1 ? video : undefined}
          resumeMs={watch?.positionMs ?? 0}
          name={name}
          play={(quality, fromStart) =>
            session && void play(client.playBest(session.sessionId, quality, fromStart))}
        />
        {state && (
          <Saving
            title={{ metaKind: kind, metaId: id, name: name || id }}
            state={state}
            videos={markable(kind, id, meta)}
            mark={mark}
          />
        )}
        {!settled && <p role="status" className="dim">Loading details</p>}
        {error && <Failure message={error} retry={retryDetails} />}
        {meta?.incomplete && (
          <Failure message="The details could not be loaded now." retry={retryDetails} />
        )}
        {meta?.fromList && !meta.incomplete && (
          <p className="dim">Only its list knows this title, so there are no details.</p>
        )}
        {about?.description && <p className="text">{about.description}</p>}
        {meta && <People meta={meta} />}
        {meta && <Links meta={meta} />}
        {meta && meta.videos.length > 1 && (
          <Episodes
            videos={meta.videos}
            chosen={video}
            choose={chooseVideo}
            watched={state?.videos ?? {}}
            mark={mark}
          />
        )}
      </div>
      {session ? (
        <SourceList
          session={session}
          name={name}
          play={(streamId) => void play(client.playStream(session.sessionId, streamId))}
        />
      ) : (
        <section className="sources" aria-label="Sources for this title">
          <header><h2>Sources</h2></header>
          {sourceError
            ? <Failure message={sourceError} retry={loadSources} />
            : <p role="status" className="dim">Finding sources</p>}
        </section>
      )}
    </div>
  );
}

const isOut = (video: Video) => {
  const day = releaseDay(video.released);
  return !day || day <= new Date();
};

/** What "watched" is about: the film, or every episode that is out. Live channels have no end. */
function markable(kind: string, id: string, meta: Meta | null): string[] {
  const [only, ...others] = meta?.videos ?? [];
  if (others.length) {
    return meta!.videos.filter((v) => v.season !== 0 && isOut(v)).map((v) => v.id);
  }
  return kind === "tv" || (!only && kind === "series") ? [] : [only?.id ?? id];
}

function Saving({ title, state: { inLibrary, videos: known }, videos, mark }: {
  title: TitleName;
  state: TitleState;
  videos: string[];
  mark: (videoIds: string[], watched: boolean) => void;
}) {
  const client = useClient();
  const what = title.metaKind === "series" ? "series " : "";
  return (
    <div className="actions">
      <button
        type="button"
        aria-pressed={inLibrary}
        onClick={() => void attempt(client.setInLibrary(title, !inLibrary))}
      >
        {inLibrary ? "In library" : "Add to library"}
      </button>
      {videos.length > 0 && <Mark what={what} videos={videos} known={known} mark={mark} />}
    </div>
  );
}

/** Marks these videos together. */
function Mark({ what, videos, known, mark }: {
  what: string;
  videos: string[];
  known: TitleState["videos"];
  mark: (videoIds: string[], watched: boolean) => void;
}) {
  const all = videos.every((id) => known[id]?.watched);
  return (
    <button type="button" onClick={() => mark(videos, !all)}>
      Mark {what}as {all ? "not " : ""}watched
    </button>
  );
}

const QUALITIES: Quality[] = ["auto", 2160, 1440, 1080, 720, "lower"];

function Play({ session, name, video, resumeMs, play }: {
  session: StreamSession | undefined;
  /** Of the title. */
  name: string;
  /** The chosen episode of a series. */
  video: Video | undefined;
  resumeMs: number;
  play: (quality: Quality | null, fromStart: boolean) => void;
}) {
  const usual = useApp((s) => s.settings.playback.quality);
  const [quality, setQuality] = useKept<Quality>("quality", usual);
  const [starting, setStarting] = useState(false);
  const picked = session?.streams.find((s) => s.streamId === session.pickedStreamId);
  const useTorrents = useApp((s) => s.settings.torrents.useTorrents);
  /** Then pressing Play asks whether they may be used. */
  const mayAsk = useTorrents === "ask" && !!session?.streams.some(
    (s) => s.kind === "torrent" && !s.hiddenBy && !s.unsupportedReason);
  const finding = !session || session.phase === "fetching";
  const youtubeId = !finding && !picked && !mayAsk
    ? session.streams.find((s) => s.youtubeId && !s.hiddenBy)?.youtubeId : null;
  const day = releaseDay(video?.released ?? null);

  let note = "Finding sources";
  if (picked) note = picked.reasons.join(", ");
  else if (!finding && mayAsk) note = "Only torrents were found.";
  else if (youtubeId) note = "Only found on YouTube.";
  else if (!finding) {
    const { streams, hiddenCount } = session;
    note = !streams.length ? "There is nothing to play."
      : hiddenCount === streams.length ? "Every source is hidden."
      : streams.some((s) => s.destination && !s.hiddenBy) ? "Only web pages were found."
      : "None of these sources can be played.";
  }
  const disabled = !session || (!finding && !picked && !mayAsk);
  const start = (fromStart: boolean) => {
    setStarting(true);
    setTimeout(() => setStarting(false), 1000);
    play(quality === usual ? null : quality, fromStart);
  };
  return (
    <div className="play">
      {video && (
        <p className="episode">
          {[number(video), video.title].filter(Boolean).join(" ")}
          <span className="dim">{day ? "" : "Date unknown"}</span>
        </p>
      )}
      {day && day > new Date() && <p>Not released until {dayName(day)}</p>}
      <div className="choices">
        {youtubeId ? (
          <button
            type="button"
            className="primary"
            data-focus="play"
            onClick={() => watchOnYouTube(youtubeId, name)}
          >
            Play on YouTube
          </button>
        ) : (
          <button
            type="button"
            className="primary"
            disabled={disabled}
            onClick={() => start(false)}
          >
            {starting ? "Play starting" : resumeMs ? `Resume from ${clock(resumeMs)}` : "Play"}
          </button>
        )}
        {resumeMs > 0 && !youtubeId && (
          <button type="button" disabled={disabled} onClick={() => start(true)}>
            Start from the beginning
          </button>
        )}
        <Choice
          label="Quality"
          value={String(quality)}
          options={QUALITIES.map((q) => ({ value: String(q), name: qualityName(q) }))}
          onChange={(value) => setQuality(QUALITIES.find((q) => String(q) === value) ?? "auto")}
        />
        <span role="status">{note}</span>
      </div>
    </div>
  );
}

function People({ meta }: { meta: Meta }) {
  const lines: [string, string][] = [
    ["Cast", meta.cast.join(", ")], ["Director", meta.directors.join(", ")],
    ["Country", meta.country ?? ""], ["Language", meta.language ?? ""],
    ["Awards", meta.awards ?? ""],
  ];
  return (
    <dl>
      {lines.filter(([, text]) => text).map(([label, text]) => (
        <div key={label}><dt>{label}</dt><dd>{text}</dd></div>
      ))}
    </dl>
  );
}

/** Trailers, and pages about the title that open in the browser. */
function Links({ meta }: { meta: Meta }) {
  const [link, setLink] = useState<WebLink | null>(null);
  const { kind: metaKind, id: metaId, trailers, links } = meta;
  if (!trailers.length && !links.some((l) => l.destination)) return null;
  return (
    <div className="actions" role="group" aria-label="Trailers and links">
      {trailers.map(({ youtubeId }, n) => (
        <button
          key={n}
          type="button"
          data-focus={`trailer-${n}`}
          onClick={() => watchOnYouTube(youtubeId, meta.name)}
        >
          {n ? `Trailer ${n + 1}` : "Trailer"}
        </button>
      ))}
      {links.map(({ name, category, destination }, index) => destination && (
        <button
          key={index}
          type="button"
          onClick={() => setLink({
            target: { type: "details", metaKind, metaId, index }, site: destination,
          })}
        >
          {name || category}
        </button>
      ))}
      {link && <LinkDialog link={link} close={() => setLink(null)} />}
    </div>
  );
}

const number = ({ season, episode }: Video) =>
  season !== null && episode !== null ? `S${season} E${episode}` : "";

/** Specials and videos without a season come last. */
const order = (season: number | null) => season || Infinity;
const seasonName = (season: number | null) =>
  season === null ? "Other videos" : season === 0 ? "Specials" : `Season ${season}`;

function Episodes({ videos, chosen, choose, watched, mark }: {
  videos: Video[];
  chosen: Video | undefined;
  choose: (videoId: string) => void;
  watched: TitleState["videos"];
  mark: (videoIds: string[], watched: boolean) => void;
}) {
  const seasons = [...new Set(videos.map((v) => v.season))].sort((a, b) =>
    order(a) === order(b) ? (b ?? -1) - (a ?? -1) : order(a) - order(b));
  const [picked, setPicked] = useKept<string | null>("season", null);
  const season = seasons.find((s) => String(s) === (picked ?? String(chosen?.season)))
    ?? seasons[0] ?? null;
  const now = new Date();
  const inSeason = videos.filter((v) => v.season === season);
  const out = inSeason.filter(isOut).map((v) => v.id);
  return (
    <section aria-label="Episodes" className="episodes">
      <div className="choices">
        <Choice
          label="Season"
          value={String(season)}
          options={seasons.map((s) => ({ value: String(s), name: seasonName(s) }))}
          onChange={setPicked}
        />
        {out.length > 0 && <Mark what="season " videos={out} known={watched} mark={mark} />}
      </div>
      <ul>
        {inSeason.map((video) => {
          const day = releaseDay(video.released);
          const watch = watched[video.id];
          return (
            <li key={video.id}>
              <button
                type="button"
                aria-pressed={video.id === chosen?.id}
                onClick={() => choose(video.id)}
              >
                <span className="number">{video.episode ?? ""}</span>
                <span className="name">{video.title}</span>
                <span className="note"><WatchNote watch={watch} /></span>
                <span className="dim">
                  {!day ? "Date unknown"
                    : day > now ? `Not released until ${dayName(day)}` : dayName(day)}
                </span>
                <WatchBar watch={watch} />
              </button>
              {out.includes(video.id) && (
                <button
                  type="button"
                  className={watch?.watched ? "tick on" : "tick"}
                  aria-label={`Mark ${video.title} as ${watch?.watched ? "not " : ""}watched`}
                  onClick={() => mark([video.id], !watch?.watched)}
                >
                  ✓
                </button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
