import { useCallback, useEffect, useRef, useState } from "react";
import { toAppError, type MetaPreview } from "@app/client";
import { Failure, Notice } from "../parts/Notice.tsx";
import { Posters } from "../parts/Poster.tsx";
import { Choice } from "../parts/Choice.tsx";
import { kindName } from "../format.ts";
import { paths, replace } from "../router.ts";
import { useApp, useClient, useKept } from "../state.ts";
import { NothingToBrowse } from "./Home.tsx";

type Loaded = { items: MetaPreview[]; nextSkip: number; hasMore: boolean };
const NOTHING: Loaded = { items: [], nextSkip: 0, hasMore: true };

export function Discover({ installId, kind, id }: {
  installId?: string;
  kind?: string;
  id?: string;
}) {
  const catalogs = useApp((s) => s.catalogs);
  const [genres, setGenres] = useKept<Record<string, string>>("genres", {});
  const catalog =
    catalogs.find((c) => c.installId === installId && c.kind === kind && c.id === id) ??
    catalogs[0];
  if (!catalog) return <NothingToBrowse />;

  const kinds = [...new Set(catalogs.map((c) => c.kind))];
  const path = paths.discover(catalog.installId, catalog.kind, catalog.id);
  const genre = genres[path] ?? (catalog.needsGenre ? (catalog.genres[0] ?? null) : null);
  const open = (next: typeof catalog | undefined) =>
    next && replace(paths.discover(next.installId, next.kind, next.id));

  return (
    <>
      <h1>{catalog.name}</h1>
      <div className="choices">
        <Choice
          label="Type"
          value={catalog.kind}
          options={kinds.map((value) => ({ value, name: kindName(value) }))}
          onChange={(value) => open(catalogs.find((c) => c.kind === value))}
        />
        <Choice
          label="List"
          value={path}
          options={catalogs.filter((c) => c.kind === catalog.kind).map((c) => ({
            value: paths.discover(c.installId, c.kind, c.id),
            name: `${c.name} (${c.addonName})`,
          }))}
          onChange={replace}
        />
        {catalog.genres.length > 0 && (
          <Choice
            label="Genre"
            value={genre ?? ""}
            options={[
              ...(catalog.needsGenre ? [] : [{ value: "", name: "All" }]),
              ...catalog.genres.map((value) => ({ value, name: value })),
            ]}
            onChange={(value) => setGenres({ ...genres, [path]: value })}
          />
        )}
      </div>
      <Titles
        key={`${path}/${genre}`}
        installId={catalog.installId}
        kind={catalog.kind}
        id={catalog.id}
        genre={genre || null}
      />
    </>
  );
}

function Titles(list: { installId: string; kind: string; id: string; genre: string | null }) {
  const client = useClient();
  const { installId, kind, id, genre } = list;
  const [loaded, setLoaded] = useKept<Loaded>(`titles/${JSON.stringify(list)}`, NOTHING);
  const [error, setError] = useState<string | null>(null);
  const end = useRef<HTMLDivElement>(null);
  const busy = useRef(false);
  const gone = useRef(false);
  const { items, nextSkip, hasMore } = loaded;

  const load = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setError(null);
    try {
      const page = await client.getCatalog({ installId, kind, id, genre, skip: nextSkip });
      if (gone.current) return;
      busy.current = false;
      setLoaded({
        items: [...items, ...page.items], nextSkip: page.nextSkip, hasMore: page.hasMore,
      });
    } catch (e) {
      busy.current = false;
      if (!gone.current) setError(toAppError(e).message);
    }
  }, [client, installId, kind, id, genre, items, nextSkip, setLoaded]);

  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);

  useEffect(() => {
    if (!hasMore || error || !end.current) return;
    const watcher = new IntersectionObserver(
      ([entry]) => entry?.isIntersecting && void load(),
      { root: end.current.closest("main"), rootMargin: "600px" },
    );
    watcher.observe(end.current);
    return () => watcher.disconnect();
  }, [hasMore, error, load]);

  if (!items.length && !hasMore) {
    return <Notice below title="This list is empty.">Choose another list or genre.</Notice>;
  }
  return (
    <>
      <Posters id="discover" items={items} className="grid" />
      <div ref={end} className="list-end" role="status">
        {error ? <Failure message={error} retry={() => void load()} />
          : !hasMore ? "That is everything in this list."
          : items.length ? "Loading more" : "Loading titles"}
      </div>
    </>
  );
}
