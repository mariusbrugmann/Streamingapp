import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import type { Filters, HdrRule, ReleaseType, StreamSession } from "@app/client";
import { LANGUAGE_CODES, languageName, linesName } from "../format.ts";
import { attempt, useApp, useClient } from "../state.ts";
import { Choice } from "./Choice.tsx";
import { Dialog } from "./Dialog.tsx";

/** Typing is over when this much time has passed. */
const TYPING_MS = 300;
const LINES = [480, 576, 720, 1080, 1440, 2160];
const CODECS = ["H.264", "HEVC", "AV1", "VP9", "MPEG-4"];
const RELEASES: [ReleaseType, string][] = [
  ["cam", "CAM"], ["telesync", "Telesync"], ["telecine", "Telecine"], ["screener", "Screener"],
  ["webRip", "WEBRip"], ["webDl", "WEB-DL"], ["bluRay", "BluRay"], ["remux", "Remux"],
];
const HDR: { value: HdrRule; name: string }[] = [
  // Many sources do not say whether they are HDR, so the others are not hidden.
  { value: "any", name: "Any" }, { value: "only", name: "HDR first" },
  { value: "never", name: "No HDR" },
];

/** The fields as they were typed. */
type Draft = Pick<Filters, "hdr" | "languages" | "blockedCodecs" | "blockedReleases"> & {
  minLines: string; maxLines: string; size: string; minRate: string; maxRate: string; words: string;
};
type Problems = Partial<Record<keyof Draft, string>>;

const EMPTY: Draft = {
  minLines: "", maxLines: "", size: "", minRate: "", maxRate: "", hdr: "any", languages: [],
  blockedCodecs: [], blockedReleases: [], words: "",
};

function toDraft(filters: Filters): Draft {
  const text = (value: number | null) => (value === null ? "" : String(value));
  return {
    ...filters, minLines: text(filters.minResolution), maxLines: text(filters.maxResolution),
    size: text(filters.maxSizeBytes && filters.maxSizeBytes / 1e9), minRate: text(filters.minMbps),
    maxRate: text(filters.maxMbps), words: filters.blockedWords.join(", "),
  };
}

function read(draft: Draft): { filters: Filters; problems: Problems } {
  const problems: Problems = {};
  const number = (field: "minLines" | "maxLines" | "size" | "minRate" | "maxRate") => {
    const text = draft[field].trim().replace(",", ".");
    const value = Number(text);
    if (!text) return null;
    if (value > 0 && Number.isFinite(value)) return value;
    problems[field] = "Type a number above zero, or nothing.";
    return null;
  };
  const [minResolution, maxResolution] = [number("minLines"), number("maxLines")];
  const [minMbps, maxMbps] = [number("minRate"), number("maxRate")];
  const size = number("size");
  const above = "This is above the highest.";
  if (minResolution && maxResolution && minResolution > maxResolution) problems.minLines = above;
  if (minMbps && maxMbps && minMbps > maxMbps) problems.minRate = above;
  const { hdr, languages, blockedCodecs, blockedReleases } = draft;
  const blockedWords = draft.words.split(",").map((word) => word.trim()).filter(Boolean);
  return {
    problems,
    filters: {
      minResolution, maxResolution, minMbps, maxMbps, hdr, languages, blockedCodecs,
      blockedReleases, blockedWords, maxSizeBytes: size && Math.max(1, Math.round(size * 1e9)),
    },
  };
}

/** Changes apply while the dialog is open, so that their effect can be seen. */
export function FilterDialog({ session, close }: { session: StreamSession; close: () => void }) {
  const client = useClient();
  const saved = useApp((s) => s.filters);
  const [draft, setDraft] = useState(() => toDraft(saved));
  const { problems } = read(draft);

  const unsent = useRef<Draft | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const send = () => {
    clearTimeout(timer.current);
    const { filters, problems } = read(unsent.current ?? EMPTY);
    if (unsent.current && !Object.keys(problems).length) void attempt(client.setFilters(filters));
    unsent.current = null;
  };
  const latest = useRef(send);
  latest.current = send;
  useEffect(() => () => latest.current(), []);
  const change = (part: Partial<Draft>) => {
    const next = { ...draft, ...part };
    setDraft(next);
    unsent.current = next;
    clearTimeout(timer.current);
    timer.current = setTimeout(() => latest.current(), TYPING_MS);
  };

  const lines = [{ value: "", name: "Any" }, ...LINES.map((n) => ({
    value: String(n), name: linesName(n),
  }))];
  const number = (field: "size" | "minRate" | "maxRate", label: string, unit: string) => (
    <Field label={label} unit={unit} problem={problems[field]}>
      {(about) => (
        <input
          {...about}
          inputMode="decimal"
          placeholder="Any"
          value={draft[field]}
          onChange={(event) => change({ [field]: event.target.value })}
        />
      )}
    </Field>
  );
  const flip = <T,>(list: T[], value: T) =>
    list.includes(value) ? list.filter((other) => other !== value) : [...list, value];
  const { languages, blockedCodecs, blockedReleases } = draft;
  const { hiddenCount, streams } = session;
  return (
    <Dialog title="Filters" close={close}>
      <div className="fields">
        <Field label="Lowest resolution" problem={problems.minLines}>
          {(about) => (
            <select
              {...about}
              value={draft.minLines}
              onChange={(event) => change({ minLines: event.target.value })}
            >
              {lines.map(({ value, name }) => <option key={value} value={value}>{name}</option>)}
            </select>
          )}
        </Field>
        <Field label="Highest resolution">
          {(about) => (
            <select
              {...about}
              value={draft.maxLines}
              onChange={(event) => change({ maxLines: event.target.value })}
            >
              {lines.map(({ value, name }) => <option key={value} value={value}>{name}</option>)}
            </select>
          )}
        </Field>
        {number("size", "Largest file", "GB")}
        {number("minRate", "Lowest bitrate", "Mbit/s")}
        {number("maxRate", "Highest bitrate", "Mbit/s")}
        <Choice label="HDR" value={draft.hdr} options={HDR} onChange={(hdr) => change({ hdr })} />
      </div>
      <fieldset>
        <legend>Languages to show first</legend>
        {languages.map((code) => (
          <button
            key={code}
            type="button"
            aria-label={`Remove ${languageName(code)}`}
            onClick={(event) => {
              // The button that was pressed goes away.
              event.currentTarget.closest("fieldset")?.querySelector("select")?.focus();
              change({ languages: flip(languages, code) });
            }}
          >
            {languageName(code)} ×
          </button>
        ))}
        <Choice
          label="Add a language"
          value=""
          options={[{ value: "", name: "Choose one" }, ...LANGUAGE_CODES
            .filter((code) => !languages.includes(code))
            .map((value) => ({ value, name: languageName(value) }))
            .sort((a, b) => a.name.localeCompare(b.name))]}
          onChange={(code) => code && change({ languages: [...languages, code] })}
        />
      </fieldset>
      <fieldset>
        <legend>Releases to hide</legend>
        {RELEASES.map(([value, name]) => (
          <Hide key={value} name={name} on={blockedReleases.includes(value)}
            flip={() => change({ blockedReleases: flip(blockedReleases, value) })} />
        ))}
      </fieldset>
      <fieldset>
        <legend>Video formats to hide</legend>
        {CODECS.map((name) => (
          <Hide key={name} name={name} on={blockedCodecs.includes(name)}
            flip={() => change({ blockedCodecs: flip(blockedCodecs, name) })} />
        ))}
      </fieldset>
      <Field label="Words to hide">
        {(about) => (
          <input
            {...about}
            placeholder="Such as dubbed, sample"
            value={draft.words}
            onChange={(event) => change({ words: event.target.value })}
          />
        )}
      </Field>
      <div className="actions foot">
        <span role="status">{hiddenText(hiddenCount, streams.length)}</span>
        <button
          type="button"
          onClick={() => {
            change(EMPTY);
            send();
          }}
        >
          Clear all
        </button>
        <button type="button" className="primary" onClick={close}>Done</button>
      </div>
    </Dialog>
  );
}

function hiddenText(hidden: number, all: number): string {
  if (!all) return "There are no sources here yet.";
  if (!hidden) return `None of the ${all} sources is hidden.`;
  if (hidden === all) return `All ${all} sources are hidden.`;
  return `${hidden} of ${all} sources ${hidden === 1 ? "is" : "are"} hidden.`;
}

type About = { id: string; "aria-invalid": boolean; "aria-describedby": string | undefined };

function Field({ label, unit, problem, children }: {
  label: string;
  unit?: string;
  problem?: string;
  children: (about: About) => ReactNode;
}) {
  const id = useId();
  const describedBy = problem ? `${id}-problem` : undefined;
  return (
    <div className="field">
      <label htmlFor={id}>{label}{unit && <span className="dim"> in {unit}</span>}</label>
      {children({ id, "aria-invalid": !!problem, "aria-describedby": describedBy })}
      {problem && <p id={describedBy} className="bad">{problem}</p>}
    </div>
  );
}

function Hide({ name, on, flip }: { name: string; on: boolean; flip: () => void }) {
  return (
    <label className="toggle">
      <input type="checkbox" aria-label={`Hide ${name}`} checked={on} onChange={flip} />
      {name}
    </label>
  );
}
