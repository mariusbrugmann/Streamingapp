import { useState, type FormEvent } from "react";
import { toAppError, type TorrentState } from "@app/client";
import { useClient } from "../state.ts";
import { Dialog } from "./Dialog.tsx";
import { Field } from "./Field.tsx";

/** The saved password never comes here, so an empty field keeps it. */
export function ProxyDialog({ now, close }: { now: TorrentState; close: () => void }) {
  const client = useClient();
  const [host, setHost] = useState(now.proxyHost ?? "");
  const [port, setPort] = useState(String(now.proxyPort ?? 1080));
  const [user, setUser] = useState(now.proxyUser ?? "");
  const [password, setPassword] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const number = /^\d{1,5}$/.test(port.trim()) ? Number(port) : 0;
  const portIsWrong = number < 1 || number > 65_535;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (portIsWrong) return;
    setProblem(null);
    try {
      await client.setTorrentProxy({
        host: host.trim(), port: number, user: user || null, password: password || null,
      });
      close();
    } catch (error) {
      setProblem(toAppError(error).message);
    }
  };
  const text = { type: "text", autoComplete: "off", spellCheck: false };
  return (
    <Dialog title="Proxy for torrents" close={close}>
      <form onSubmit={(event) => void submit(event)}>
        <div className="fields">
          <Field label="Address">
            {(about) => (
              <input {...about} {...text} required value={host}
                onChange={(event) => setHost(event.target.value)} />
            )}
          </Field>
          <Field label="Port" problem={portIsWrong ? "Type a number from 1 to 65535." : undefined}>
            {(about) => (
              <input {...about} {...text} inputMode="numeric" value={port}
                onChange={(event) => setPort(event.target.value)} />
            )}
          </Field>
          <Field label="Name, if it needs one">
            {(about) => (
              <input {...about} {...text} value={user}
                onChange={(event) => setUser(event.target.value)} />
            )}
          </Field>
          <Field label="Password">
            {(about) => (
              <input {...about} {...text} type="password" autoComplete="new-password"
                placeholder={now.hasPassword ? "Keep the saved one" : undefined} value={password}
                onChange={(event) => setPassword(event.target.value)} />
            )}
          </Field>
        </div>
        <p className="dim">
          Changing the proxy stops a torrent that plays. Windows encrypts the password.
        </p>
        {problem && <p role="alert" className="bad">{problem}</p>}
        <div className="actions">
          <button type="submit" className="primary">Save and test</button>
          <button type="button" onClick={close}>Cancel</button>
        </div>
      </form>
    </Dialog>
  );
}
