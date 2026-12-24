import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, open, shows, type ScenarioName, type Shown,
} from "./help.ts";

const next = "S1 E2 · Weather Permitting";
const states: Partial<Record<ScenarioName, Shown>> = {
  "player-choosing": { text: ["Nine Winters", "Finding the best source"], action: "Cancel" },
  "player-opening": { text: "Opening the video", action: "Cancel" },
  "player-fallback": { text: ["Trying another source", "Attempt 2 of 4"], action: "Cancel" },
  "player-playing": { text: ["Nine Winters", "S1 E1 · The Long Table"], action: "Pause" },
  "player-paused": { text: "12:34", action: "Play" },
  "player-buffering": { text: "Loading 40%", action: "Pause" },
  "player-switching-now": { text: ["Changing source", "12:34", "Nine Winters"], action: "Sources" },
  "player-switching": { text: "Changing source. This one plays until the new one is ready." },
  "player-reconnecting": { text: ["Connection lost. Reconnecting", "12:34"], action: "Sources" },
  "player-notice": { text: "The server did not respond in time." },
  "player-chosen-failed": {
    text: ["The source you chose did not play", "The server replied with error 404."],
    action: "Try the next one",
  },
  "player-all-failed": {
    text: ["No source could be played", "The server replied with error 404."],
    action: "Back to sources",
  },
  "player-next-soon": { text: [/Next episode in \d s/, next], action: "Play now" },
  "player-ended": { text: "The end", action: "Back to the title" },
  "player-ended-next": { text: ["The end", next], action: "Play next episode" },
};

for (const [name, shown] of Object.entries(states)) {
  test(`${name} shows its message and action`, async ({ page }) => {
    await open(page, name as ScenarioName);
    await shows(page, shown);
    await accessible(page);
  });
}

test("an open player with nothing to play says so", async ({ page }) => {
  await open(page, "home", "/player");
  await shows(page, { text: "Nothing is playing", action: "Go to Home" });
});

const position = (page: Page) => page.getByRole("slider", { name: "Position" });
const seconds = async (page: Page) => Number(await position(page).getAttribute("aria-valuenow"));
/** Playing a film from its page, so that every step can be taken back. */
async function start(page: Page) {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await control(page, /^Play/).click();
  await expect(control(page, "Pause")).toBeVisible();
}

test("each player key does its job, and none while typing", async ({ page }) => {
  await open(page, "player-paused");
  const press = (key: string) => page.keyboard.press(key);
  await expect(position(page)).toHaveAttribute("aria-valuetext", /^12:34 of/);
  await press("ArrowRight");
  await expect(position(page)).toHaveAttribute("aria-valuetext", /^12:44 of/);
  await press("ArrowLeft");
  await press("ArrowLeft");
  await expect(position(page)).toHaveAttribute("aria-valuetext", /^12:24 of/);
  const volume = page.getByRole("slider", { name: "Volume" });
  await press("ArrowDown");
  await expect(volume).toHaveValue("95");
  await press("ArrowUp");
  await expect(volume).toHaveValue("100");
  await press("m");
  await expect(control(page, "Turn sound on")).toBeVisible();
  await press("M");
  await expect(control(page, "Mute")).toBeVisible();
  await press("f");
  await expect(control(page, "Leave fullscreen")).toBeVisible();
  await press("f");
  await expect(control(page, "Fullscreen")).toBeVisible();
  await page.mouse.dblclick(400, 200);
  await expect(control(page, "Leave fullscreen")).toBeVisible();
  await press("k");
  await expect(control(page, "Pause")).toBeVisible();
  await press("Space");
  await expect(control(page, "Play")).toBeVisible();

  // On a control, a key belongs to the control.
  await volume.focus();
  await press("ArrowLeft");
  await expect(volume).toHaveValue("99");
  await expect(position(page)).toHaveAttribute("aria-valuetext", /^12:24 of/);
  await control(page, "Mute").focus();
  await press("Space");
  await expect(control(page, "Turn sound on")).toBeVisible();
  await expect(control(page, "Play")).toBeVisible();
  // In a list, letters choose from the list.
  await control(page, "Sources").click();
  await page.getByLabel("Sort").focus();
  await press("k");
  await press("m");
  await expect(control(page, "Play")).toBeVisible();
  await expect(control(page, "Turn sound on")).toBeVisible();

  await open(page, "player-playing");
  await expect(control(page, "Pause")).toBeVisible();
  await press("n");
  await expect(page.getByText(next)).toBeVisible();
});

test("controls hide and return", async ({ page }) => {
  await page.clock.install();
  await open(page, "player-playing");
  const pause = control(page, "Pause");
  await expect(pause).toBeVisible();
  await page.clock.runFor(2500);
  await expect(pause).toBeVisible();
  await page.clock.runFor(1000);
  await expect(pause).toBeHidden();
  const cursor = () => page.evaluate(() => getComputedStyle(document.querySelector("main")!).cursor);
  expect(await cursor()).toBe("none");
  await page.mouse.move(300, 300);
  await expect(pause).toBeVisible();
  expect(await cursor()).not.toBe("none");
  await page.clock.runFor(3500);
  await expect(pause).toBeHidden();
  // The keyboard brings them back and keeps them while it is on one.
  await page.keyboard.press("Tab");
  await expect(pause).toBeVisible();
  await page.clock.runFor(4000);
  await expect(pause).toBeVisible();
  // A click does not hold them.
  await pause.click();
  await expect(control(page, "Play")).toBeVisible();
  await page.clock.runFor(4000);
  await expect(control(page, "Play")).toBeVisible();
  await control(page, "Play").click();
  await page.clock.runFor(4000);
  await expect(pause).toBeHidden();
  // An open menu does.
  await page.mouse.move(320, 320);
  await page.getByRole("button", { name: /^Quality/ }).click();
  await page.clock.runFor(4000);
  await expect(pause).toBeVisible();
});

test("keys work from the moment the controls appear", async ({ page }) => {
  await page.addInitScript(() => {
    const observer = new MutationObserver(() => {
      if (!document.querySelector('[aria-label="Volume"]')) return;
      observer.disconnect();
      const press = new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true });
      document.body.dispatchEvent(press);
    });
    observer.observe(document, { childList: true, subtree: true });
  });
  await open(page, "player-playing");
  await expect(page.getByRole("slider", { name: "Volume" })).toHaveValue("95");
});

test("quick volume presses all count", async ({ page }) => {
  await open(page, "player-playing");
  await expect(control(page, "Pause")).toBeVisible();
  const volume = page.getByRole("slider", { name: "Volume" });
  for (let n = 0; n < 5; n++) await page.keyboard.press("ArrowDown");
  await expect(volume).toHaveValue("75");
  await page.waitForTimeout(400);
  await expect(volume).toHaveValue("75");
});

test("seeking shows the chosen time until the player reports it", async ({ page }) => {
  await open(page, "player-playing");
  const bar = (await position(page).boundingBox())!;
  const x = bar.x + bar.width / 2;
  await page.mouse.move(bar.x + 20, bar.y + bar.height / 2);
  await page.mouse.down();
  await page.mouse.move(x, bar.y + bar.height / 2);
  expect(Math.abs((await seconds(page)) - 3360)).toBeLessThan(20);
  await page.mouse.up();
  for (let n = 0; n < 12; n++) {
    expect(Math.abs((await seconds(page)) - 3360)).toBeLessThan(20);
    await page.waitForTimeout(50);
  }
});

test("disabled qualities say why", async ({ page }) => {
  await open(page, "player-playing");
  await page.getByRole("button", { name: /^Quality/ }).click();
  const items = page.getByRole("menuitemradio");
  await expect(items).toHaveCount(6);
  const missing = items.filter({ hasText: "1440p" });
  await expect(missing).toContainText("No source at this quality");
  await expect(missing).toHaveAttribute("aria-disabled", "true");
  await accessible(page);
  await missing.click({ force: true });
  await expect(items).toHaveCount(6);
  await items.filter({ hasText: "720p" }).click();
  await expect(items).toHaveCount(0);
  await expect(page.getByRole("button", { name: /^Quality 720p/ })).toBeVisible();
});

test("menus work with the keyboard", async ({ page }) => {
  await open(page, "player-paused");
  await page.getByRole("button", { name: /^Subtitles/ }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitemradio", { name: "Off" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Subtitles English" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitemradio", { name: "English", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(page).toHaveURL(/#\/player$/);
  await page.getByRole("button", { name: /^Speed/ }).click();
  await page.getByRole("menuitemradio", { name: "1.5×" }).click();
  await expect(page.getByRole("button", { name: "Speed 1.5×" })).toBeVisible();
  await page.getByRole("button", { name: /^Audio/ }).click();
  await page.getByRole("menuitemradio", { name: "Deutsch" }).click();
  await expect(page.getByRole("button", { name: "Audio Deutsch" })).toBeVisible();
});

test("countdown can be cancelled or skipped", async ({ page }) => {
  await open(page, "player-next-soon");
  await control(page, "Stay here").click();
  await expect(page.getByText(/Next episode in/)).toHaveCount(0);
  await open(page, "home", "/");
  await open(page, "player-next-soon");
  await control(page, "Play now").click();
  await expect(page.getByText(next)).toBeVisible();
  await expect(page.getByText(/Next episode in/)).toHaveCount(0);
});

test("another source can be chosen while playing", async ({ page }) => {
  await start(page);
  await control(page, "Sources").click();
  const list = page.getByRole("list", { name: "Sources" }).getByRole("listitem");
  await expect(list.filter({ hasText: "Playing now" })).toHaveCount(1);
  await expect(page.getByText(/Started in 0\.7 s/)).toBeVisible();
  await accessible(page);
  await list.filter({ hasText: "720p" }).getByRole("button").click();
  await expect(page.getByText("Changing source")).toBeVisible();
  await expect(control(page, "Pause")).toBeVisible();
  await control(page, "Sources").click();
  await expect(list.filter({ hasText: "720p" })).toContainText("Playing now");
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(page).toHaveURL(/#\/player$/);
});

test("Esc leaves fullscreen, then the player", async ({ page }) => {
  await start(page);
  await page.keyboard.press("f");
  await expect(control(page, "Leave fullscreen")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(control(page, "Fullscreen")).toBeVisible();
  await expect(page).toHaveURL(/#\/player$/);
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/title\/movie\/m1$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Paper Lanterns");
  // One more step back is the page before the title, not the player.
  await page.goForward();
  await expect(page.getByText("Nothing is playing")).toBeVisible();
});

test("leaving returns to the episode that was playing", async ({ page }) => {
  await open(page, "detail-series");
  await expect(page.getByText("6 found")).toBeVisible();
  await control(page, /^Play/).click();
  await expect(control(page, "Pause")).toBeVisible();
  await page.keyboard.press("n");
  await expect(page.getByText(next)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(/#\/title\/series\/s2\/e1-2$/);
  await expect(page.getByRole("button", { name: /^2 Weather/ })).toHaveAttribute(
    "aria-pressed", "true",
  );
});

test("an unknown length is not shown as zero", async ({ page }) => {
  await open(page, "player-reconnecting");
  await expect(position(page)).toHaveAttribute("aria-valuetext", "12:34, length unknown");
});

test("the bar stays as it is while another source opens", async ({ page }) => {
  await open(page, "player-playing");
  await control(page, "Sources").click();
  await page.getByRole("list", { name: "Sources" }).getByRole("button").nth(1).click();
  await expect(page.locator("header.bar")).toBeVisible();
  for (let n = 0; n < 24; n++) {
    await expect(position(page)).toHaveAttribute("aria-valuetext", /^12:.* of 1:52:00$/,
      { timeout: 1 });
    await page.waitForTimeout(50);
  }
});

test("a failed choice offers the next source", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await page.getByRole("button", { name: /1080p dead/ }).click();
  await expect(page.getByText("The source you chose did not play")).toBeVisible();
  await control(page, "Try the next one").click();
  await expect(control(page, "Pause")).toBeVisible();
});

const solid = (page: Page) =>
  page.evaluate(() =>
    ["html", "body", "#root", "main", ".player"].some((part) => {
      const { backgroundColor } = getComputedStyle(document.querySelector(part)!);
      return !/, 0\)$/.test(backgroundColor);
    }));

test("the page is opaque until the first frame", async ({ page }) => {
  for (const name of ["player-choosing", "player-opening", "player-fallback", "player-all-failed",
    "player-ended"] as const) {
    await open(page, name);
    await expect(page.getByRole("button").first()).toBeVisible();
    expect(await solid(page), name).toBe(true);
  }
  await open(page, "player-playing");
  await expect(control(page, "Pause")).toBeVisible();
  expect(await solid(page)).toBe(false);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "Nine Winters" })).toBeVisible();
  expect(await solid(page)).toBe(true);
});

test("controls are readable over white, black and moving video", async ({ page }) => {
  for (const name of ["player-paused", "player-next-soon", "player-buffering", "player-notice",
    "player-switching"] as const) {
    await open(page, name);
    await expect(control(page, /^(Play|Pause)$/)).toBeVisible();
    // Whatever plays behind it, every word must stand on something solid.
    const bare = await page.evaluate(() => {
      const found: string[] = [];
      const words = document.createTreeWalker(document.querySelector("main")!, NodeFilter.SHOW_TEXT);
      while (words.nextNode()) {
        const parent = words.currentNode.parentElement!;
        if (!words.currentNode.textContent?.trim() || !parent.checkVisibility()) continue;
        if (parent.closest("title")) continue;
        let at: Element | null = parent;
        const clear = (part: Element) => {
          const [, alpha = "1"] = /rgba\(.*, ([\d.]+)\)/.exec(
            getComputedStyle(part).backgroundColor) ?? [];
          return Number(alpha) < 1;
        };
        while (at && clear(at)) at = at.parentElement;
        if (!at) found.push(words.currentNode.textContent);
      }
      return found;
    });
    expect(bare, name).toEqual([]);
    for (const video of ["#fff", "#000"]) {
      await page.evaluate((color) => (document.documentElement.style.background = color), video);
      await accessible(page);
    }
  }
});

test("the player fits every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    for (const name of ["player-paused", "player-next-soon", "player-all-failed"] as const) {
      await open(page, name);
      await expect(page.getByRole("button").first()).toBeVisible();
      await fits(page);
      const outside = await page.evaluate(() =>
        [...document.querySelectorAll("button, input")].filter((part) => {
          const box = part.getBoundingClientRect();
          return part.checkVisibility() && (box.left < 0 || box.right > innerWidth
            || box.top < 0 || box.bottom > innerHeight);
        }).map((part) => part.outerHTML));
      expect(outside, `${name} ${size.width}`).toEqual([]);
    }
  }
});
