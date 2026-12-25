import { useState, type ReactNode } from "react";
import type { MetaPreview } from "@app/client";
import { paths } from "../router.ts";
import { rememberPreview } from "../state.ts";

export function Poster({ item, focusId, reachable, onFocus, children }: {
  item: MetaPreview;
  /** Finds the poster again after going back. */
  focusId: string;
  /** Only one poster of a group is a stop for the Tab key. Arrow keys reach the others. */
  reachable: boolean;
  onFocus?: () => void;
  /** Shown below the name, instead of the year. */
  children?: ReactNode;
}) {
  const [broken, setBroken] = useState(false);
  return (
    <a
      className={`poster ${item.posterShape}`}
      href={`#${paths.title(item.kind, item.id)}`}
      data-focus={focusId}
      tabIndex={reachable ? 0 : -1}
      onFocus={onFocus}
      onClick={() => rememberPreview(item)}
    >
      <span className="art">
        {item.poster && !broken ? (
          <img
            src={item.poster}
            alt=""
            loading="lazy"
            draggable={false}
            referrerPolicy="no-referrer"
            onError={() => setBroken(true)}
          />
        ) : (
          <span className="stand-in" aria-hidden="true">{item.name}</span>
        )}
      </span>
      <span className="name">{item.name}</span>
      {children ?? (item.releaseInfo && <span className="dim">{item.releaseInfo}</span>)}
    </a>
  );
}

/** Posters that share one stop for the Tab key. */
export function Posters({ id, items, className, about }: {
  id: string;
  items: MetaPreview[];
  className: string;
  /** What to say about each instead of its year. */
  about?: (index: number) => ReactNode;
}) {
  const [active, setActive] = useState(0);
  return (
    <div className={className} data-posters={id}>
      {items.map((item, index) => (
        <Poster
          // Without its place, so that it keeps the focus when others arrive before it.
          key={`${item.kind}/${item.id}`}
          item={item}
          focusId={`${id}/${index}`}
          reachable={index === Math.min(active, items.length - 1)}
          onFocus={() => setActive(index)}
        >
          {about?.(index)}
        </Poster>
      ))}
    </div>
  );
}
