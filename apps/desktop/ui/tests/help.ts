import AxeBuilder from "@axe-core/playwright";
import { expect, type Locator, type Page } from "@playwright/test";
import type { Command } from "@app/client";
import { scenarios, type ScenarioName } from "@app/client/mock";

export { scenarios, type ScenarioName };

export const SIZES = [
  { width: 960, height: 600 },
  { width: 1280, height: 720 },
  { width: 1920, height: 1080 },
  { width: 3840, height: 2160 },
];

export async function open(page: Page, name: ScenarioName, route = scenarios[name].route) {
  await page.goto(`/?scenario=${name}#${route}`);
}

/** What a state must say, and the button or link it must offer. */
export type Shown = { text?: string | RegExp | (string | RegExp)[]; action?: string | RegExp };

export async function shows(page: Page, { text = [], action }: Shown) {
  for (const wanted of [text].flat()) {
    await expect(page.getByText(wanted).filter({ visible: true }).first()).toBeVisible();
  }
  if (action) await expect(control(page, action)).toBeVisible();
}

export function control(page: Page, name: string | RegExp): Locator {
  return page.getByRole("button", { name }).or(page.getByRole("link", { name })).first();
}

/** Links to titles, without other links around them. */
export function posters(within: Page | Locator): Locator {
  return within.locator("[data-posters] > a");
}

export async function accessible(page: Page) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  const found = violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join("\n")}`);
  expect(found).toEqual([]);
}

/** Fails when anything reaches past the right edge. */
export async function fits(page: Page) {
  const wide = await page.evaluate(() => {
    const seen = document.scrollingElement!.scrollWidth - innerWidth;
    const inside = [...document.querySelectorAll("main, dialog")].map(
      (part) => part.scrollWidth - part.clientWidth,
    );
    return Math.max(seen, ...inside);
  });
  expect(wide).toBeLessThanOrEqual(0);
}

export async function hasVisibleFocus(page: Page) {
  const ring = await page.evaluate(() => {
    const style = getComputedStyle(document.activeElement!);
    return style.outlineStyle !== "none" && parseFloat(style.outlineWidth) >= 2;
  });
  expect(ring).toBe(true);
}

/** The commands of one kind that the interface has sent so far. */
export async function sent<T extends Command["type"]>(
  page: Page, type: T,
): Promise<Extract<Command, { type: T }>[]> {
  const all = await page.evaluate(() =>
    (window as unknown as { sentCommands: Command[] }).sentCommands);
  return all.filter((command): command is Extract<Command, { type: T }> => command.type === type);
}
