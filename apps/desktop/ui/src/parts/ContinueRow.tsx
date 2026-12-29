import { useLayoutEffect, useRef, useState } from "react";
import type { WatchItem } from "@app/client";
import { go } from "../router.ts";
import { attempt, openTitle, useApp, useClient } from "../state.ts";
import { Icon } from "./icons.tsx";
import { Poster } from "./Poster.tsx";
import { WatchBar, WatchNote } from "./Watch.tsx";

const keyOf = ({ meta }: WatchItem) => `${meta.kind}/${meta.id}`;

/** Videos to go on with, the last one large. They are saved on this computer, so no addon is needed to list them. */
export function ContinueRow() {
  const client = useClient();
  const items = useApp((s) => s.continueWatching);
  const [active, setActive] = useState<string | null>(null);
  const section = useRef<HTMLElement>(null);
  /** The title that is being removed, and the one to go to after that. */
  const removing = useRef<{ gone: string; next: string | null } | null>(null);

  useLayoutEffect(() => {
    const { gone, next } = removing.current ?? {};
    if (!gone || items.some((item) => keyOf(item) === gone)) return;
    removing.current = null;
    const index = items.findIndex((item) => keyOf(item) === next);
    const link = section.current?.querySelectorAll<HTMLElement>("a.poster")[index];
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

  const [last, ...others] = items as [WatchItem, ...WatchItem[]];
  const parts = (item: WatchItem, index: number) => {
    const { meta, label, watch } = item;
    const key = keyOf(item);
    const tabIndex = key === reachable ? 0 : -1;
    const verb = watch?.positionMs ? "Resume" : "Play";
    return (
      <>
        <Poster item={meta} focusId={`continue/${key}`} reachable={key === reachable}>
          {label && <span className="episode-name dim">{label}</span>}
          <WatchNote watch={watch} />
        </Poster>
        <WatchBar watch={watch} />
        <div className="actions">
          <button
            type="button"
            className="resume"
            tabIndex={tabIndex}
            data-focus={`resume/${key}`}
            aria-label={`${verb} ${meta.name}`}
            onClick={() => void resume(item)}
          >
            <Icon name="play" /> {verb}
          </button>
          <button
            type="button"
            className="icon quiet"
            tabIndex={tabIndex}
            title="Remove from Continue watching"
            aria-label={`Remove ${meta.name} from Continue watching`}
            onClick={() => void remove(item, index)}
          >
            <Icon name="close" />
          </button>
        </div>
      </>
    );
  };

  return (
    // The arrow keys go from the large one to the others.
    <section className="continue" aria-label="Continue watching" data-posters="continue" ref={section}>
      <div className="band" onFocus={() => setActive(keyOf(last))}>
        {parts(last, 0)}
      </div>
      {others.length > 0 && (
        <div className="row">
          <header><h2>Continue watching</h2></header>
          <div className="scroller" data-strip="continue">
            <ul className="strip">
              {others.map((item, index) => (
                <li
                  key={keyOf(item)}
                  className={item.meta.posterShape}
                  onFocus={() => setActive(keyOf(item))}
                >
                  {parts(item, index + 1)}
                </li>
              ))}
            </ul>
          </div>
        </div>
      )}
    </section>
  );
}
