import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { TorrentSettings as Saved, TorrentUse } from "@app/client";
import { useSettings } from "../state.ts";
import { Choice } from "./Choice.tsx";
import { Field } from "./Field.tsx";
import { TorrentNotice } from "./TorrentNotice.tsx";
import { TorrentProxy } from "./TorrentProxy.tsx";

/** The limits as they were typed. */
type Draft = { upload: string; disk: string };

function read({ upload, disk }: Draft) {
  const whole = (text: string, from: number, to: number) => {
    const value = Number(text);
    return text.trim() && Number.isInteger(value) && value >= from && value <= to ? value : null;
  };
  const uploadLimitKb = whole(upload, 64, 100_000);
  return { uploadLimitKb, uploadIsWrong: !!upload.trim() && !uploadLimitKb,
    diskLimitGb: whole(disk, 1, 500) };
}

/**
 * A limit applies when its field is left or with Enter: half a number could delete data or
 * upload without a limit. One that makes no sense is not sent.
 */
export function TorrentSettings() {
  const [{ torrents: saved }, changeSettings] = useSettings();
  const [draft, setDraft] = useState<Draft>(() => ({
    upload: String(saved.uploadLimitKb ?? ""), disk: String(saved.diskLimitGb),
  }));
  const { uploadIsWrong, diskLimitGb } = read(draft);
  const [accepting, setAccepting] = useState(false);

  const save = (change: Partial<Saved>) => {
    changeSettings((now) => ({ ...now, torrents: { ...now.torrents, ...change } }));
  };
  const unsent = useRef<Draft | null>(null);
  const send = () => {
    if (!unsent.current) return;
    const { uploadLimitKb, uploadIsWrong, diskLimitGb } = read(unsent.current);
    unsent.current = null;
    if (!uploadIsWrong && diskLimitGb) save({ uploadLimitKb, diskLimitGb });
  };
  const latest = useRef(send);
  latest.current = send;
  useEffect(() => () => latest.current(), []);
  const type = (part: Partial<Draft>) => {
    const next = { ...draft, ...part };
    setDraft(next);
    unsent.current = next;
  };

  const typed = {
    inputMode: "numeric" as const,
    onBlur: send,
    onKeyDown: (event: KeyboardEvent) => event.key === "Enter" && send(),
  };

  const uses: { value: TorrentUse; name: string }[] = [
    { value: "ask", name: "Ask first" }, { value: "on", name: "On" }, { value: "off", name: "Off" },
  ];
  return (
    <>
      <div className="fields">
        <Choice
          label="Use torrents"
          value={saved.useTorrents}
          options={uses}
          onChange={(useTorrents) => (useTorrents === "on"
            ? setAccepting(true) : save({ useTorrents }))}
        />
        <Field label="Upload limit" unit="kB/s"
          problem={uploadIsWrong ? "Type a number from 64 to 100000, or nothing." : undefined}>
          {(about) => (
            <input
              {...about}
              {...typed}
              placeholder="No limit"
              value={draft.upload}
              onChange={(event) => type({ upload: event.target.value })}
            />
          )}
        </Field>
        <Field label="Most disk space while a torrent plays" unit="GB"
          problem={diskLimitGb ? undefined : "Type a number from 1 to 500."}>
          {(about) => (
            <input
              {...about}
              {...typed}
              value={draft.disk}
              onChange={(event) => type({ disk: event.target.value })}
            />
          )}
        </Field>
      </div>
      <p className="dim">What a torrent stores is deleted when you stop watching.</p>
      {accepting && (
        <TorrentNotice cancel={() => setAccepting(false)} answered={() => setAccepting(false)} />
      )}
      <TorrentProxy />
    </>
  );
}
