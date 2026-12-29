import { useRef, type ReactNode } from "react";
import type { CatalogRow, MetaPreview } from "@app/client";
import { kindName } from "../format.ts";
import { paths } from "../router.ts";
import { Icon } from "./icons.tsx";
import { Failure } from "./Notice.tsx";
import { Posters } from "./Poster.tsx";

export function Row({ row, retry }: { row: CatalogRow; retry: () => void }) {
  if (row.status === "empty" || (row.status === "ready" && !row.items.length)) return null;
  const name = row.catalogName;
  return (
    <Strip
      id={row.rowId}
      name={name}
      label={`${name}, ${kindName(row.kind)}, ${row.addonName}`}
      note={`${kindName(row.kind)} from ${row.addonName}`}
      items={row.items}
      link={
        <a href={`#${paths.discover(row.installId, row.kind, row.catalogId)}`}>See all {name}</a>
      }
    >
      {row.status === "error" && (
        <Failure message={row.message ?? "This list could not be loaded."} retry={retry} />
      )}
      {row.status === "loading" && (
        <div className="strip placeholders" role="status" aria-label={`Loading ${name}`}>
          {Array.from({ length: 12 }, (_, n) => <span key={n} />)}
        </div>
      )}
    </Strip>
  );
}

/** Posters side by side, with a heading. */
export function Strip({ id, name, label = name, note, items, link, about, children }: {
  id: string;
  name: string;
  label?: string;
  note?: string;
  items: MetaPreview[];
  link?: ReactNode;
  about?: (index: number) => ReactNode;
  /** Shown instead of posters while there are none. */
  children?: ReactNode;
}) {
  const strip = useRef<HTMLDivElement>(null);
  const scroll = (direction: 1 | -1) =>
    strip.current?.scrollBy({ left: direction * strip.current.clientWidth * 0.8 });
  return (
    <section className="row" aria-label={label}>
      <header>
        <h2>{name}</h2>
        {note && <span className="dim">{note}</span>}
        <span className="end">
          {link}
          {items.length > 0 && (
            <>
              <button
                type="button"
                className="icon quiet"
                aria-label={`Scroll ${name} left`}
                onClick={() => scroll(-1)}
              >
                <Icon name="left" />
              </button>
              <button
                type="button"
                className="icon quiet"
                aria-label={`Scroll ${name} right`}
                onClick={() => scroll(1)}
              >
                <Icon name="right" />
              </button>
            </>
          )}
        </span>
      </header>
      {children}
      {items.length > 0 && (
        <div className="scroller" ref={strip} data-strip={id}>
          <Posters id={id} items={items} className="strip" about={about} />
        </div>
      )}
    </section>
  );
}
