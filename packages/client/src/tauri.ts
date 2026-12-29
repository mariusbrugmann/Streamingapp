import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Transport } from "./client.ts";
import type { AppEvent, Reply } from "./generated/api.ts";

/** Listening starts a moment later, so stopping has to wait for it. */
function on<T>(name: string, listener: (value: T) => void): () => void {
  const stop = listen<T>(name, (event) => listener(event.payload));
  return () => void stop.then((end) => end());
}

/** Tells of each change of the accent colour of Windows, as "#rrggbb". */
export const onAccent = (listener: (accent: string) => void) => on("accent", listener);

/** The connection to the real app. */
export function tauriTransport(): Transport {
  // Events sent before anyone listens would be lost, so the first command waits.
  let ready: Promise<unknown> = Promise.resolve();
  return {
    send: async (command) => {
      await ready;
      return invoke<Reply>("dispatch", { command });
    },
    listen: (onEvent) => {
      const stop = listen<AppEvent>("app", (event) => onEvent(event.payload));
      ready = stop;
      return () => void stop.then((end) => end());
    },
    setFullscreen: (on) => invoke("set_fullscreen", { on }),
    onFullscreen: (listener) => on("fullscreen", listener),
  };
}
