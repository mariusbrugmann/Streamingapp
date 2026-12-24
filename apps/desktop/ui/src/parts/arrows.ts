import type { KeyboardEvent } from "react";

/** Moves between posters: sideways within a group, up and down to the nearest one. */
export function moveWithArrows(event: KeyboardEvent<HTMLElement>) {
  const from = (event.target as Element).closest<HTMLElement>("[data-posters] > a");
  if (!from || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  let to: Element | null | undefined;
  if (event.key === "ArrowRight") to = from.nextElementSibling;
  else if (event.key === "ArrowLeft") to = from.previousElementSibling;
  else if (event.key === "ArrowDown") to = nearest(event.currentTarget, from, 1);
  else if (event.key === "ArrowUp") to = nearest(event.currentTarget, from, -1);
  else return;
  event.preventDefault();
  if (to instanceof HTMLElement) {
    to.focus({ preventScroll: true });
    to.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}

function nearest(page: Element, from: Element, direction: 1 | -1): Element | null {
  const here = from.getBoundingClientRect();
  const middle = (box: DOMRect) => box.left + box.width / 2;
  let best: Element | null = null;
  let least = Infinity;
  for (const other of page.querySelectorAll("[data-posters] > a")) {
    const box = other.getBoundingClientRect();
    const away = direction === 1 ? box.top - here.bottom : here.top - box.bottom;
    if (away < 0) continue;
    // The closest line of posters wins, whatever is to the side.
    const distance = away * 1000 + Math.abs(middle(box) - middle(here));
    if (distance < least) [best, least] = [other, distance];
  }
  return best;
}
