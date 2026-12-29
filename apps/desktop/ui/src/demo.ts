import { film } from "@app/client/mock";

/** A moving picture where the app has its video: behind the page. */
export function pretendVideo() {
  // Not a style element, which the policy of the app forbids.
  const { style } = document.documentElement;
  const picture = `#0d1b3e url("${film(!matchMedia("(prefers-reduced-motion: reduce)").matches)}") center / cover`;
  const show = () => {
    const shown = document.documentElement.classList.contains("video");
    if (shown === !!style.background) return;
    style.background = shown ? picture : "";
  };
  new MutationObserver(show).observe(document.documentElement, { attributeFilter: ["class"] });
  show();
}

/**
 * Whoever loads the page around this one has not chosen it yet. Then taking the focus would make
 * that page jump here, so that waits until someone does something in it.
 */
export function waitForFocus() {
  const { focus } = HTMLElement.prototype;
  HTMLElement.prototype.focus = () => {};
  const begin = () => { HTMLElement.prototype.focus = focus; };
  for (const type of ["pointerdown", "keydown"]) {
    addEventListener(type, begin, { capture: true, once: true });
  }
}
