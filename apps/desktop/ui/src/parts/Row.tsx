import { useRef } from "react";
import type { CatalogRow } from "@app/client";
import { kindName } from "../format.ts";
import { paths } from "../router.ts";
import { Failure } from "./Notice.tsx";
import { Posters } from "./Poster.tsx";

export function Row({ row, retry }: { row: CatalogRow; retry: () => void }) {
  const strip = useRef<HTMLDivElement>(null);
  if (row.status === "empty") return null;
  const scroll = (direction: 1 | -1) =>
    strip.current?.scrollBy({ left: direction * strip.current.clientWidth * 0.8 });
  const name = row.catalogName;
  return (
    <section className="row" aria-label={`${name}, ${kindName(row.kind)}, ${row.addonName}`}>
      <header>
        <h2>{name}</h2>
        <span className="dim">{kindName(row.kind)} from {row.addonName}</span>
        <span className="end">
          <a href={`#${paths.discover(row.installId, row.kind, row.catalogId)}`}>See all {name}</a>
          {row.status === "ready" && (
            <>
              <button type="button" aria-label={`Scroll ${name} left`} onClick={() => scroll(-1)}>
                ‹
              </button>
              <button type="button" aria-label={`Scroll ${name} right`} onClick={() => scroll(1)}>
                ›
              </button>
            </>
          )}
        </span>
      </header>
      {row.status === "error" && (
        <Failure message={row.message ?? "This list could not be loaded."} retry={retry} />
      )}
      {row.status === "loading" && (
        <div className="strip placeholders" role="status" aria-label={`Loading ${name}`}>
          {Array.from({ length: 12 }, (_, n) => <span key={n} />)}
        </div>
      )}
      {row.status === "ready" && (
        <div className="scroller" ref={strip} data-strip={row.rowId}>
          <Posters id={row.rowId} items={row.items} className="strip" />
        </div>
      )}
    </section>
  );
}
