import type { State, StreamSession } from "@app/client";

/** What happened, for asking someone for help. It must not hold anything private. */
export function report(state: State, session: StreamSession): string {
  const { player } = state;
  const lines = [`Sources: ${session.streams.length}, hidden ${session.hiddenCount}, ${session.phase}`];
  for (const addon of session.addons) {
    const installed = state.addons.find((a) => a.installId === addon.installId);
    const time = addon.elapsedMs === null ? "" : `, ${addon.elapsedMs} ms`;
    const message = addon.message ? `, ${addon.message}` : "";
    lines.push(`${host(installed?.displayUrl)}: ${addon.status}, ${addon.count} found${time}${message}`);
  }
  if (player.sessionId === session.sessionId) {
    const { timing } = player;
    lines.push(`Player: ${player.phase}, attempt ${player.attempt} of ${player.maxAttempts}`);
    if (timing) {
      lines.push(`Start: chosen ${timing.chosenMs} ms, sent ${timing.loadSentMs} ms, ` +
        `opened ${timing.openedMs ?? "?"} ms, picture ${timing.firstFrameMs ?? "?"} ms`);
    }
    for (const { message } of player.failures) lines.push(`Failed: ${message}`);
  }
  // Messages come from servers and addons, which can put links in them.
  return lines.join("\n").replace(/\S*:\/\/\S*/g, "[link]");
}

function host(address: string | null | undefined): string {
  return /^\w+:\/\/([^/]+)/.exec(address ?? "")?.[1] ?? "pasted addon";
}
