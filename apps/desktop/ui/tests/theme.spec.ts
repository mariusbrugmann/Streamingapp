import { expect, test, type Page } from "@playwright/test";
import type { Palette } from "../src/theme.ts";
import { accessible, control, open, type ScenarioName } from "./help.ts";

/** The accents that Windows offers, and the ends of what someone can mix. */
const ACCENTS = `FFB900 FF8C00 F7630C CA5010 DA3B01 EF6950 D13438 FF4343 E74856 E81123 EA005E C30052
  E3008C BF0077 C239B3 9A0089 0078D7 0063B1 8E8CD8 6B69D6 8764B8 744DA9 B146C2 881798 0099BC 2D7D9A
  00B7C3 038387 00B294 018574 00CC6A 10893E 7A7574 5D5A58 68768A 515C6B 567C73 486860 498205 107C10
  767676 4C4A48 69797E 4A5459 647C64 525E54 847545 7E735F 000000 FFFFFF 00FF00 0000FF`.split(/\s+/);

function luminance(hex: string) {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const c = parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const contrast = (a: string, b: string) => {
  const [dark, light] = [luminance(a), luminance(b)].sort((x, y) => x - y) as [number, number];
  return (light + 0.05) / (dark + 0.05);
};

type Accents = { setAccent: (accent: unknown) => void };
async function setAccent(page: Page, accent: unknown) {
  await page.waitForFunction(() => "setAccent" in window);
  await page.evaluate((next) => (window as unknown as Accents).setAccent(next), accent);
}

/** The colours the page uses now. */
const colours = (page: Page) => page.evaluate(() => {
  const { style } = document.documentElement;
  return Object.fromEntries([...style].filter((name) => name.startsWith("--"))
    .map((name) => [name.slice(2), style.getPropertyValue(name)])) as Palette;
});

/** `logo.rs` expects the same of the window's icon. */
test("the logo has two tones of the accent", async ({ page }) => {
  await open(page, "home");
  await expect(page.locator(".top .logo")).toBeVisible();
  for (const [accent, mark, behind] of [
    ["#0078d4", "#0078d4", "#7fbbe9"], ["#ffb900", "#ffb900", "#ffdc7f"],
    ["#000000", "#4d4d4d", "#a6a6a6"],
  ]) {
    await setAccent(page, accent);
    expect(await colours(page)).toMatchObject({ mark, "mark-behind": behind });
  }
});

for (const colorScheme of ["dark", "light"] as const) {
  test(`every accent can be read in ${colorScheme} mode`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await open(page, "home");
    for (const accent of ACCENTS) {
      await setAccent(page, `#${accent}`);
      const now = await colours(page);
      for (const text of ["text", "dim", "good", "bad"] as const) {
        for (const on of ["ground", "panel", "raised"] as const) {
          expect(contrast(now[text], now[on]), `${text} on ${on}, ${accent}`)
            .toBeGreaterThanOrEqual(4.5);
        }
      }
      expect(contrast(now["on-accent"], now.accent), accent).toBeGreaterThanOrEqual(4.5);
      expect(contrast(now["on-accent"], now["accent-hover"]), accent).toBeGreaterThanOrEqual(4.5);
      expect(contrast(now["on-band"], now.band), accent).toBeGreaterThanOrEqual(4.5);
      expect(contrast(now.accent, now.ground), accent).toBeGreaterThanOrEqual(3);
    }
  });
}

test("the colours are those of AI Rewriter", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await open(page, "home");
  await setAccent(page, "#ffb900");
  expect(await colours(page)).toMatchObject({
    ground: "#231e14", panel: "#322e24", text: "#ececf2", accent: "#ffb900", "on-accent": "#14141a",
  });
  // The default of Windows 10 is too dark for a dark label and too light for a white one.
  await setAccent(page, "#0078d7");
  expect(await colours(page)).toMatchObject({
    ground: "#111924", panel: "#222933", accent: "#0081e6", "on-accent": "#14141a",
  });
  await setAccent(page, "#ffb900");
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(() => colours(page)).toMatchObject({
    ground: "#f7f2ea", panel: "#ebe6de", text: "#1c1c22", "on-accent": "#14141a",
    // Only the band can show this yellow as it is.
    band: "#ffb900",
  });
});

test("what is no colour changes nothing", async ({ page }) => {
  await open(page, "home");
  await setAccent(page, "#107c10");
  const before = await colours(page);
  for (const odd of [null, "", "red", "#12", 7]) await setAccent(page, odd);
  expect(await colours(page)).toEqual(before);
});

test("the player stays dark, and the title is light again after it", async ({ page }) => {
  const scheme = () => page.evaluate(() => document.documentElement.style.colorScheme);
  await page.emulateMedia({ colorScheme: "light" });
  await open(page, "player-playing", "/title/movie/m1");
  await expect(control(page, "Play")).toBeEnabled();
  expect(await scheme()).toBe("light");
  await control(page, "Play").click();
  await expect(control(page, "Pause")).toBeVisible();
  expect(await scheme()).toBe("dark");
  // A change in Windows meanwhile does not undo that.
  await setAccent(page, "#e81123");
  expect(await scheme()).toBe("dark");
  await page.goBack();
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  expect(await scheme()).toBe("light");
});

const PAGES: ScenarioName[] = ["home-continue", "detail-watched", "sources-status", "library",
  "addons", "settings", "profiles-many", "sources-all-failed"];
for (const [colorScheme, accent] of [
  ["light", "#ffb900"], ["light", "#0078d7"], ["light", "#767676"],
  ["dark", "#ffb900"], ["dark", "#0078d7"], ["dark", "#4c4a48"],
] as const) {
  test(`pages are readable in ${colorScheme} mode with ${accent}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    for (const name of PAGES) {
      await open(page, name);
      await setAccent(page, accent);
      await expect(page.locator("main > *").first()).toBeVisible();
      await accessible(page);
    }
  });
}
