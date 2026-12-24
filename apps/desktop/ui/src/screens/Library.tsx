import type { LibraryItem, Progress } from "@app/client";
import { Choice } from "../parts/Choice.tsx";
import { Notice } from "../parts/Notice.tsx";
import { Posters } from "../parts/Poster.tsx";
import { WatchBar, WatchNote } from "../parts/Watch.tsx";
import { kindName } from "../format.ts";
import { useApp, useKept } from "../state.ts";

const SHOW = [
  { value: "all", name: "All" }, { value: "new", name: "Not started" },
  { value: "inProgress", name: "In progress" }, { value: "watched", name: "Watched" },
] satisfies { value: Progress | "all"; name: string }[];

type Order = "watched" | "name" | "added";
const ORDERS: { value: Order; name: string }[] = [
  { value: "watched", name: "Recently watched" }, { value: "name", name: "Name" },
  { value: "added", name: "Recently added" },
];
const COMPARE: Record<Order, (a: LibraryItem, b: LibraryItem) => number> = {
  watched: (a, b) => (b.watchedAt ?? 0) - (a.watchedAt ?? 0) || b.addedAt - a.addedAt,
  name: (a, b) => a.meta.name.localeCompare(b.meta.name),
  added: (a, b) => b.addedAt - a.addedAt,
};

export function Library() {
  const library = useApp((s) => s.library);
  const [show, setShow] = useKept<Progress | "all">("show", "all");
  const [kind, setKind] = useKept("kind", "");
  const [order, setOrder] = useKept<Order>("order", "watched");

  if (!library.length) {
    return (
      <Notice
        title="Nothing is saved yet"
        action={<a className="button primary" href="#/discover">Find a title</a>}
      >
        Press “Add to library” on a title’s page to keep it here.
      </Notice>
    );
  }
  const kinds = [...new Set(library.map((item) => item.meta.kind))].sort();
  const items = library
    .filter((item) => (show === "all" || item.progress === show)
      && (!kinds.includes(kind) || item.meta.kind === kind))
    .sort(COMPARE[order]);
  return (
    <>
      <h1>Library</h1>
      <div className="choices">
        <Choice label="Show" value={show} options={SHOW} onChange={setShow} />
        <Choice
          label="Type"
          value={kinds.includes(kind) ? kind : ""}
          options={[
            { value: "", name: "All" },
            ...kinds.map((value) => ({ value, name: kindName(value) })),
          ]}
          onChange={setKind}
        />
        <Choice label="Sort" value={order} options={ORDERS} onChange={setOrder} />
      </div>
      {items.length ? (
        <Posters
          id="library"
          items={items.map((item) => item.meta)}
          className="grid"
          about={(index) => <About item={items[index]!} />}
        />
      ) : (
        <Notice
          below
          title="No title matches"
          action={
            <button
              type="button"
              className="primary"
              onClick={() => {
                setShow("all");
                setKind("");
              }}
            >
              Show everything
            </button>
          }
        />
      )}
    </>
  );
}

function About({ item: { meta, progress, nextLabel, watch } }: { item: LibraryItem }) {
  if (progress === "watched") return <span className="good">Watched</span>;
  if (progress === "new") return meta.releaseInfo && <span className="dim">{meta.releaseInfo}</span>;
  return (
    <>
      <WatchBar watch={watch} />
      {nextLabel && <span className="episode-name dim">{nextLabel}</span>}
      <WatchNote watch={watch} />
    </>
  );
}
