import { useEffect, useState, type ReactNode } from "react";
import type { MetaPreview } from "@app/client";
import { paths } from "../router.ts";
import { rememberPreview } from "../state.ts";

/** When to try again after no address worked, in ms. */
const AGAIN_AFTER = [2000, 10_000, 60_000];

/** The first of these that loads. Until one does, the name stands in for it. */
function Picture({ addresses, name }: { addresses: string[]; name: string }) {
  const [failures, setFailures] = useState(0);
  const [waiting, setWaiting] = useState(false);
  const address = addresses[failures % addresses.length];

  useEffect(() => {
    if (!waiting) return;
    const again = () => setWaiting(false);
    const delay = AGAIN_AFTER[failures / addresses.length - 1];
    const timer = delay === undefined ? undefined : setTimeout(again, delay);
    addEventListener("online", again);
    return () => {
      clearTimeout(timer);
      removeEventListener("online", again);
    };
  }, [waiting, failures, addresses.length]);

  if (!address || waiting) return <span className="stand-in" aria-hidden="true">{name}</span>;
  return (
    <img
      // Another element for each try, because the same address would not be asked again.
      key={failures}
      src={address}
      alt=""
      loading="lazy"
      draggable={false}
      referrerPolicy="no-referrer"
      onError={() => {
        setFailures(failures + 1);
        setWaiting((failures + 1) % addresses.length === 0);
      }}
    />
  );
}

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
  const addresses = [item.poster, item.otherPoster].filter((address) => address !== null);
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
        <Picture key={addresses.join(" ")} addresses={addresses} name={item.name} />
      </span>
      <span className="words">
        <span className="name">{item.name}</span>
        {children ?? (item.releaseInfo && <span className="dim">{item.releaseInfo}</span>)}
      </span>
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
