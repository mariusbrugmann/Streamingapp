import { useEffect, useRef, useState } from "react";
import type { TorrentSettings as Saved, TorrentUse } from "@app/client";
import { attempt, useApp, useClient } from "../state.ts";
import { Choice } from "./Choice.tsx";
import { Field } from "./Field.tsx";

/** Typing is over when this much time has passed. */
const TYPING_MS = 300;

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

/** Changes apply at once. A limit that makes no sense is not sent. */
export function TorrentSettings() {
  const client = useClient();
  const saved = useApp((s) => s.settings.torrents);
  const [draft, setDraft] = useState<Draft>(() => ({
    upload: String(saved.uploadLimitKb ?? ""), disk: String(saved.diskLimitGb),
  }));
  const { uploadIsWrong, diskLimitGb } = read(draft);

  const save = (change: Partial<Saved>) => {
    const { torrents } = client.state().settings;
    void attempt(client.updateSettings({ torrents: { ...torrents, ...change } }));
  };
  const unsent = useRef<Draft | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const send = () => {
    clearTimeout(timer.current);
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
    clearTimeout(timer.current);
    timer.current = setTimeout(() => latest.current(), TYPING_MS);
  };

  const [cleared, setCleared] = useState(false);
  const clear = async () => {
    if (await attempt(client.clearTorrentData())) setCleared(true);
  };
  const uses: { value: TorrentUse; name: string }[] = [
    { value: "ask", name: "Ask first" }, { value: "on", name: "On" }, { value: "off", name: "Off" },
  ];
  return (
    <fieldset>
      <legend>Torrents</legend>
      <div className="fields">
        <Choice
          label="Use torrents"
          value={saved.useTorrents}
          options={uses}
          onChange={(useTorrents) => save({ useTorrents })}
        />
        <Field label="Upload limit" unit="kB/s"
          problem={uploadIsWrong ? "Type a number from 64 to 100000, or nothing." : undefined}>
          {(about) => (
            <input
              {...about}
              inputMode="numeric"
              placeholder="No limit"
              value={draft.upload}
              onChange={(event) => type({ upload: event.target.value })}
            />
          )}
        </Field>
        <Field label="Disk space" unit="GB"
          problem={diskLimitGb ? undefined : "Type a number from 1 to 500."}>
          {(about) => (
            <input
              {...about}
              inputMode="numeric"
              value={draft.disk}
              onChange={(event) => type({ disk: event.target.value })}
            />
          )}
        </Field>
      </div>
      {saved.useTorrents === "on" && (
        <p className="dim">
          While you watch a torrent, it is also uploaded, and others can see your IP address.
        </p>
      )}
      <button type="button" onClick={() => void clear()}>
        {cleared ? "Torrent data cleared" : "Clear torrent data"}
      </button>
    </fieldset>
  );
}
