import { useCallback, useEffect, useState } from "react";
import {
  toAppError, type Meta, type Quality, type StreamSession, type Video,
} from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { Failure } from "../parts/Notice.tsx";
import { SourceList } from "../parts/SourceList.tsx";
import { dayName, qualityName, releaseDay } from "../format.ts";
import { go, paths, replace } from "../router.ts";
import { attempt, closeTitle, knownPreview, openTitle, useApp, useClient, useKept } from "../state.ts";

type Details = { meta: Meta | null; error: string | null };

export function Detail({ kind, id, videoId }: {
  kind: string;
  id: string;
  videoId: string | null;
}) {
  const client = useClient();
  const [details, setDetails] = useKept<Details>("details", { meta: null, error: null });
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [sourceError, setSourceError] = useState<string | null>(null);
  const { meta, error } = details;
  const about = meta ?? knownPreview(kind, id);
  const name = about?.name ?? "";
  const session = useApp((s) => (sessionId ? s.sessions[sessionId] : undefined));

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

  return (
    <div className="detail">
      <div className="about">
        {meta?.background && (
          <img
            className="backdrop"
            src={meta.background}
            alt=""
            referrerPolicy="no-referrer"
            onError={(event) => (event.currentTarget.hidden = true)}
          />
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
          play={(quality) => session && void play(client.playBest(session.sessionId, quality))}
        />
        {!settled && <p role="status" className="dim">Loading details</p>}
        {error && <Failure message={error} retry={retryDetails} />}
        {about?.description && <p className="text">{about.description}</p>}
        {meta && <People meta={meta} />}
        {meta && meta.videos.length > 1 && (
          <Episodes videos={meta.videos} chosen={video} choose={chooseVideo} />
        )}
      </div>
      {session ? (
        <SourceList
          session={session}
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

const QUALITIES: Quality[] = ["auto", 2160, 1440, 1080, 720, "lower"];

function Play({ session, video, play }: {
  session: StreamSession | undefined;
  /** The chosen episode of a series. */
  video: Video | undefined;
  play: (quality: Quality | null) => void;
}) {
  const [quality, setQuality] = useKept<Quality>("quality", "auto");
  const [starting, setStarting] = useState(false);
  const picked = session?.streams.find((s) => s.streamId === session.pickedStreamId);
  const finding = !session || session.phase === "fetching";
  const day = releaseDay(video?.released ?? null);

  let note = "Finding sources";
  if (picked) note = picked.reasons.join(", ");
  else if (!finding) {
    const { streams, hiddenCount } = session;
    note = !streams.length ? "There is nothing to play."
      : hiddenCount === streams.length ? "Every source is hidden."
      : "None of these sources can be played.";
  }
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
        <button
          type="button"
          className="primary"
          disabled={!session || (!finding && !picked)}
          onClick={() => {
            setStarting(true);
            setTimeout(() => setStarting(false), 1000);
            play(quality === "auto" ? null : quality);
          }}
        >
          {starting ? "Play starting" : "Play"}
        </button>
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

const number = ({ season, episode }: Video) =>
  season !== null && episode !== null ? `S${season} E${episode}` : "";

/** Specials and videos without a season come last. */
const order = (season: number | null) => season || Infinity;
const seasonName = (season: number | null) =>
  season === null ? "Other videos" : season === 0 ? "Specials" : `Season ${season}`;

function Episodes({ videos, chosen, choose }: {
  videos: Video[];
  chosen: Video | undefined;
  choose: (videoId: string) => void;
}) {
  const seasons = [...new Set(videos.map((v) => v.season))].sort((a, b) =>
    order(a) === order(b) ? (b ?? -1) - (a ?? -1) : order(a) - order(b));
  const [picked, setPicked] = useKept<string | null>("season", null);
  const season = seasons.find((s) => String(s) === (picked ?? String(chosen?.season)))
    ?? seasons[0] ?? null;
  const now = new Date();
  return (
    <section aria-label="Episodes" className="episodes">
      <Choice
        label="Season"
        value={String(season)}
        options={seasons.map((s) => ({ value: String(s), name: seasonName(s) }))}
        onChange={setPicked}
      />
      <ul>
        {videos.filter((v) => v.season === season).map((video) => {
          const day = releaseDay(video.released);
          return (
            <li key={video.id}>
              <button
                type="button"
                aria-pressed={video.id === chosen?.id}
                onClick={() => choose(video.id)}
              >
                <span className="number">{video.episode ?? ""}</span>
                <span className="name">{video.title}</span>
                <span className="dim">
                  {!day ? "Date unknown"
                    : day > now ? `Not released until ${dayName(day)}` : dayName(day)}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
