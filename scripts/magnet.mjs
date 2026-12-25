// Reads magnet links.

/** What an addon would say about it, or null when it is no usable magnet link. */
export function streamOf(magnet) {
  if (!magnet?.startsWith("magnet:?")) return null;
  const parts = new URLSearchParams(magnet.slice("magnet:?".length));
  const infoHash = parts.getAll("xt")
    .map((topic) => /^urn:btih:([0-9a-f]{40})$/i.exec(topic)?.[1]).find(Boolean)?.toLowerCase();
  if (!infoHash) return null;
  const trackers = parts.getAll("tr").map((tracker) => `tracker:${tracker}`);
  return { name: "The torrent", infoHash, sources: [...trackers, `dht:${infoHash}`] };
}
