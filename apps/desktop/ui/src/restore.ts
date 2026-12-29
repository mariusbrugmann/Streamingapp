import { useLayoutEffect, type RefObject } from "react";
import { onLeave, usePlace } from "./router.ts";

type Spot = { top: number; strips: [string, number][]; focus: string | null };
const spots = new Map<number, Spot>();
const GIVE_UP_MS = 3000;

/** Puts scrolling and focus back after going back, and at the top of a new page. */
export function useRestoredPage(page: RefObject<HTMLElement | null>) {
  const { key, returned } = usePlace();

  useLayoutEffect(() => onLeave((left) => {
    const main = page.current;
    if (!main) return;
    const strips = [...main.querySelectorAll<HTMLElement>("[data-strip]")];
    const focused = document.activeElement?.closest<HTMLElement>("[data-focus]");
    spots.set(left, {
      top: main.scrollTop,
      strips: strips.map((strip) => [strip.dataset["strip"]!, strip.scrollLeft]),
      focus: focused?.dataset["focus"] ?? null,
    });
  }), [page]);

  useLayoutEffect(() => {
    const main = page.current;
    if (!main) return;
    const spot = returned ? spots.get(key) : undefined;
    if (!spot) {
      main.scrollTop = 0;
      // Someone who is typing a search goes on typing.
      if (!(document.activeElement instanceof HTMLInputElement)) main.focus({ preventScroll: true });
      return;
    }
    const put = () => {
      for (const [id, left] of spot.strips) {
        const strip = main.querySelector(`[data-strip="${CSS.escape(id)}"]`);
        if (strip) strip.scrollLeft = left;
      }
      main.scrollTop = spot.top;
      const focus = spot.focus &&
        main.querySelector<HTMLElement>(`[data-focus="${CSS.escape(spot.focus)}"]`);
      if (focus) focus.focus({ preventScroll: true });
      return Math.abs(main.scrollTop - spot.top) < 2 && (!spot.focus || !!focus);
    };
    main.focus({ preventScroll: true });
    if (put()) return;
    // Parts of the page can still be loading.
    const watcher = new MutationObserver(() => put() && stop());
    const stop = () => {
      watcher.disconnect();
      clearTimeout(limit);
      for (const event of ["wheel", "keydown", "pointerdown"]) removeEventListener(event, stop);
    };
    const limit = setTimeout(stop, GIVE_UP_MS);
    watcher.observe(main, { childList: true, subtree: true });
    for (const event of ["wheel", "keydown", "pointerdown"]) addEventListener(event, stop);
    return stop;
  }, [key, returned, page]);
}
