import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, open, sent, shows, type ScenarioName, type Shown,
} from "./help.ts";

const next = "S1 E2 · Weather Permitting";
const states: Partial<Record<ScenarioName, Shown>> = {
  "player-choosing": { text: ["Nine Winters", "Finding the best source"], action: "Cancel" },
  "player-opening": { text: "Opening the video", action: "Cancel" },
  "player-fallback": { text: ["Trying another source", "Attempt 2 of 4"], action: "Cancel" },
  "player-peers": { text: ["Opening the video", "Looking for peers"], action: "Cancel" },
  "player-torrent": { text: "Nine Winters", action: "Pause" },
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
  "player-subtitles": { text: "S1 E1 · The Long Table", action: /^Subtitles/ },
  "player-next-soon": { text: [/Next episode in \d s/, next], action: "Play now" },
  "player-next-offered": { text: ["Next episode", next], action: "Watch credits" },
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
  await expect(page.getByRole("menuitemradio", { name: /^English In the video/ })).toBeFocused();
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
  // The film goes on, so its keys must keep working.
  await expect(control(page, "Play now")).not.toBeFocused();
  await control(page, "Watch credits").click();
  await expect(page.getByText(/Next episode/)).toHaveCount(0);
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
  await list.filter({ hasText: "720p" }).getByRole("button").first().click();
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
  await page.getByRole("button", { name: "Play 1080p dead" }).click();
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

test("the controls float clear of the edges", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "player-paused");
    await expect(control(page, "Play")).toBeVisible();
    for (const bar of await page.locator(".bar").all()) {
      const box = (await bar.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(10);
      expect(box.y).toBeGreaterThanOrEqual(10);
      expect(box.x + box.width).toBeLessThanOrEqual(size.width - 10);
      expect(box.y + box.height).toBeLessThanOrEqual(size.height - 10);
    }
    await page.goto("about:blank");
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

const subtitles = (page: Page) => page.getByRole("button", { name: /^Subtitles/ });
const menu = (page: Page) => page.getByRole("menu");
const track = (page: Page, name: string | RegExp) => page.getByRole("menuitemradio", { name });

test("300 subtitles can be reached by keyboard", async ({ page }) => {
  await open(page, "player-subtitles");
  await subtitles(page).press("Enter");
  await expect(page.getByRole("menuitemradio")).toHaveCount(303);
  await accessible(page);
  // The chosen language and those in the video come first, then the alphabet.
  const groups = await menu(page).getByRole("group").evaluateAll((all) =>
    all.map((group) => group.getAttribute("aria-label")));
  expect(groups.slice(0, 5)).toEqual(["Subtitles", "German", "English", "Arabic", "Danish"]);
  await expect(track(page, /^Deutsch/)).toBeFocused();
  for (const [key, language] of [["s", "Spanish"], ["s", "Swedish"], ["s", "Spanish"], ["a", "Arabic"]]) {
    await page.keyboard.press(key!);
    const group = menu(page).getByRole("group", { name: language });
    await expect(group.getByRole("menuitemradio").first()).toBeFocused();
    await expect(group.getByRole("menuitemradio").first()).toBeInViewport();
  }
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(menu(page)).toHaveCount(0);
  await expect(subtitles(page)).toBeFocused();
  await expect(subtitles(page)).toHaveAccessibleName(/Arabic 2/);
});

test("the subtitle menu fits every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "player-subtitles");
    await subtitles(page).click();
    const box = (await menu(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(size.width);
    // Whatever is on the list, the rest is always in sight.
    await expect(page.getByRole("menuitem", { name: "Open a file" })).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole("menuitem", { name: /^Larger/ })).toBeInViewport({ ratio: 1 });
    await fits(page);
    await page.goto("about:blank");
  }
});

test("a failed subtitle says so and the video goes on", async ({ page }) => {
  await open(page, "player-subtitles");
  await subtitles(page).click();
  await expect(track(page, /^Danish broken.*Could not be loaded/)).toBeVisible();
  await track(page, /^Finnish broken/).click();
  await expect(page.getByText("These subtitles could not be loaded.")).toBeVisible();
  await expect(control(page, "Pause")).toBeVisible();
  await expect(subtitles(page)).toHaveAccessibleName(/Deutsch/);
});

const file = (size: number) =>
  ({ name: "Film.nl.srt", mimeType: "text/plain", buffer: Buffer.alloc(size, "a") });

test("opens a subtitle file", async ({ page }) => {
  await open(page, "player-subtitles");
  const pick = async (size: number) => {
    await subtitles(page).click();
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Open a file" }).click();
    await (await chooser).setFiles(file(size));
  };
  await pick(5 * 1024 * 1024 + 1);
  await expect(page.getByRole("alert")).toContainText("larger than 5 MB");
  expect(await sent(page, "addSubtitleFile")).toEqual([]);
  await page.getByRole("alert").getByRole("button", { name: "Close" }).click();
  // The same file can be picked again, and no byte is lost on the way.
  for (const size of [100_001, 100_001]) await pick(size);
  await expect.poll(async () => (await sent(page, "addSubtitleFile")).length).toBe(2);
  // A browser stays silent when the value does not change.
  await expect(page.locator('input[type="file"]')).toHaveValue("");
  const [command] = await sent(page, "addSubtitleFile");
  expect(command?.name).toBe("Film.nl.srt");
  expect(Buffer.from(command!.content, "base64").equals(file(100_001).buffer)).toBe(true);
  await expect(subtitles(page)).toHaveAccessibleName(/Film\.nl\.srt/);
});

test("delay and size keep the menu open", async ({ page }) => {
  await open(page, "player-subtitles");
  const item = (name: RegExp) => page.getByRole("menuitem", { name });
  await subtitles(page).click();
  // Faster than the player can report.
  await item(/^Later/).click({ clickCount: 3 });
  await expect(menu(page)).toContainText("0.3 s later");
  await item(/^Earlier/).click();
  await item(/^Larger/).click();
  await expect(menu(page)).toContainText("0.2 s later");
  await expect(menu(page)).toContainText("110%");
  await item(/^Reset/).click();
  await expect(menu(page)).toContainText("In time");
  await item(/^Earlier/).click();
  await expect(menu(page)).toContainText("0.1 s earlier");
  expect((await sent(page, "setSubtitleDelay")).map((c) => c.delayMs))
    .toEqual([100, 200, 300, 200, 0, -100]);
  expect((await sent(page, "setSubtitleSize")).map((c) => c.percent)).toEqual([110]);
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
});

test("z and x shift the subtitles and say so", async ({ page }) => {
  await open(page, "player-subtitles");
  await expect(control(page, "Pause")).toBeVisible();
  for (const key of ["x", "x", "x", "z"]) await page.keyboard.press(key);
  await expect(page.getByText("Subtitles 0.2 s later")).toBeVisible();
  expect((await sent(page, "setSubtitleDelay")).map((c) => c.delayMs)).toEqual([100, 200, 300, 200]);
});

test("two quick presses of pause count as two", async ({ page }) => {
  await open(page, "player-playing");
  await expect(control(page, "Pause")).toBeVisible();
  await page.locator("main").evaluate((main) => {
    for (const _ of [1, 2]) main.dispatchEvent(new KeyboardEvent("keydown", { key: "k", bubbles: true }));
  });
  await expect.poll(async () => (await sent(page, "setPaused")).map((c) => c.paused))
    .toEqual([true, false]);
  await expect(control(page, "Pause")).toBeVisible();
});

test("filters can be changed while playing", async ({ page }) => {
  await open(page, "player-playing");
  await control(page, "Sources").click();
  await control(page, "Filters").click();
  const dialog = page.getByRole("dialog");
  // Keys belong to the dialog, not to the player behind it.
  await dialog.getByLabel("Words to hide").fill("k m f");
  await dialog.getByLabel("Hide AV1").press("Space");
  await expect(dialog.getByLabel("Hide AV1")).toBeChecked();
  await dialog.getByRole("button", { name: "Done" }).focus();
  await page.keyboard.press("k");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Sources" })).toBeVisible();
  await expect(control(page, "Pause")).toBeVisible();
  expect(await sent(page, "setPaused")).toEqual([]);
});
