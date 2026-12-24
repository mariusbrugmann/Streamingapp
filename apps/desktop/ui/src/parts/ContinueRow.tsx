import { useLayoutEffect, useRef, useState } from "react";
import type { WatchItem } from "@app/client";
import { go } from "../router.ts";
import { attempt, openTitle, useApp, useClient } from "../state.ts";
import { Poster } from "./Poster.tsx";
import { WatchBar, WatchNote } from "./Watch.tsx";

const keyOf = ({ meta }: WatchItem) => `${meta.kind}/${meta.id}`;

/** Videos to go on with. They are saved on this computer, so no addon is needed to list them. */
export function ContinueRow() {
  const client = useClient();
  const items = useApp((s) => s.continueWatching);
  const [active, setActive] = useState<string | null>(null);
  const list = useRef<HTMLUListElement>(null);
  /** The title that is being removed, and the one to go to after that. */
  const removing = useRef<{ gone: string; next: string | null } | null>(null);

  useLayoutEffect(() => {
    const { gone, next } = removing.current ?? {};
    if (!gone || items.some((item) => keyOf(item) === gone)) return;
    removing.current = null;
    const index = items.findIndex((item) => keyOf(item) === next);
    const link = list.current?.children[index]?.querySelector<HTMLElement>("a");
    (link ?? document.querySelector("main"))?.focus();
  }, [items]);

  if (!items.length) return null;
  const reachable = items.some((item) => keyOf(item) === active) ? active : keyOf(items[0]!);

  const resume = async ({ meta, videoId }: WatchItem) => {
    const start = openTitle(client, meta.kind, meta.id, videoId, meta.name)
      .then((sessionId) => client.playBest(sessionId, null));
    if (await attempt(start)) go("/player");
  };
  const remove = async (item: WatchItem, index: number) => {
    const next = items[index + 1] ?? items[index - 1];
    removing.current = { gone: keyOf(item), next: next ? keyOf(next) : null };
    const { kind, id } = item.meta;
    if (!(await attempt(client.removeFromContinue(kind, id)))) removing.current = null;
  };

  return (
    <section className="row" aria-label="Continue watching">
      <header><h2>Continue watching</h2></header>
      <div className="scroller" data-strip="continue">
        <ul className="strip" data-posters="continue" ref={list}>
          {items.map((item, index) => {
            const { meta, label, watch } = item;
            const key = keyOf(item);
            const tabIndex = key === reachable ? 0 : -1;
            return (
              <li key={key} className={meta.posterShape} onFocus={() => setActive(key)}>
                <Poster item={meta} focusId={`continue/${key}`} reachable={key === reachable}>
                  {label && <span className="episode-name dim">{label}</span>}
                  <WatchNote watch={watch} />
                </Poster>
                <WatchBar watch={watch} />
                <div className="actions">
                  <button
                    type="button"
                    tabIndex={tabIndex}
                    data-focus={`resume/${key}`}
                    aria-label={`${watch?.positionMs ? "Resume" : "Play"} ${meta.name}`}
                    onClick={() => void resume(item)}
                  >
                    {watch?.positionMs ? "Resume" : "Play"}
                  </button>
                  <button
                    type="button"
                    tabIndex={tabIndex}
                    aria-label={`Remove ${meta.name} from Continue watching`}
                    onClick={() => void remove(item, index)}
                  >
                    Remove
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      </div>
    </section>
  );
}
