import { expect, test, type Locator, type Page } from "@playwright/test";
import type { Settings } from "@app/client";
import { SIZES, accessible, control, fits, hasVisibleFocus, open, sent, shows } from "./help.ts";

const section = (page: Page, name: string) => page.getByRole("region", { name });
const saves = async (page: Page) => (await sent(page, "updateSettings")).map((c) => c.settings);
const items = (list: Locator) => list.getByRole("listitem");

/** Goes somewhere without starting over. */
const visit = (page: Page, path: string) =>
  page.evaluate((to) => void (location.hash = to), path);

test("every control shows what is saved and saves the whole settings once", async ({ page }) => {
  await open(page, "settings");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Settings");
  const playback = section(page, "Playback");
  await expect(playback.getByLabel("Usual quality")).toHaveValue("1080");
  await expect(playback.getByLabel("Play the next episode")).not.toBeChecked();
  // It means nothing while the next episode never starts by itself.
  await expect(playback.getByLabel("during the credits")).toHaveCount(0);
  await expect(playback.getByLabel("Test links")).toBeChecked();
  await expect(playback.getByLabel("Use the graphics card")).toBeChecked();
  await accessible(page);
  const before = {
    playback: {
      quality: 1080, autoplayNext: false, nextDuringCredits: true, testLinks: true,
      hardwareDecoding: true,
    },
    languages: { audio: ["jpn", "eng"], showSubtitles: true, subtitles: ["eng", "deu", "fra"] },
    subtitleStyle: { yellow: true, boxed: false },
    torrents: { useTorrents: "ask", uploadLimitKb: 1000, diskLimitGb: 10 },
    openStremioLinks: false, lookForUpdates: true,
  } satisfies Settings;
  const steps: [() => Promise<unknown>, (s: Settings) => unknown][] = [
    [() => playback.getByLabel("Usual quality").selectOption("720p"),
      (s) => (s.playback.quality = 720)],
    [() => playback.getByLabel("Play the next episode").check(),
      (s) => (s.playback.autoplayNext = true)],
    [() => playback.getByLabel("during the credits").uncheck(),
      (s) => (s.playback.nextDuringCredits = false)],
    [() => playback.getByLabel("Test links").uncheck(), (s) => (s.playback.testLinks = false)],
    [() => playback.getByLabel("Use the graphics card").uncheck(),
      (s) => (s.playback.hardwareDecoding = false)],
    [() => section(page, "Languages").getByLabel("Show subtitles").uncheck(),
      (s) => (s.languages.showSubtitles = false)],
    [() => section(page, "Subtitles").getByLabel("Colour").selectOption("White"),
      (s) => (s.subtitleStyle.yellow = false)],
    [() => section(page, "Subtitles").getByLabel("Dark box").check(),
      (s) => (s.subtitleStyle.boxed = true)],
    [() => section(page, "Links").getByRole("checkbox").check(),
      (s) => (s.openStremioLinks = true)],
  ];
  const wanted: Settings = structuredClone(before);
  for (const [at, [act, change]] of steps.entries()) {
    await act();
    change(wanted);
    await expect.poll(() => saves(page)).toHaveLength(at + 1);
    expect((await saves(page)).at(-1)).toEqual(wanted);
  }
});

test("changes made at once are all kept", async ({ page }) => {
  await open(page, "settings");
  await expect(section(page, "Playback")).toBeVisible();
  await page.evaluate(() => {
    for (const box of document.querySelectorAll<HTMLInputElement>("section input[type=checkbox]")) {
      if (box.closest("section")?.textContent?.startsWith("Playback")) box.click();
    }
  });
  await expect.poll(async () => (await saves(page)).at(-1)?.playback).toEqual({
    quality: 1080, autoplayNext: true, nextDuringCredits: true, testLinks: false,
    hardwareDecoding: false,
  });
});

test("the size of subtitles is the player's", async ({ page }) => {
  await open(page, "settings");
  const subtitles = section(page, "Subtitles");
  await expect(subtitles.getByText("100%")).toBeVisible();
  await subtitles.getByRole("button", { name: "Larger" }).click();
  await expect(subtitles.getByText("110%")).toBeVisible();
  expect((await sent(page, "setSubtitleSize")).map((c) => c.percent)).toEqual([110]);
});

test("a refused change goes back and says why", async ({ page }) => {
  await open(page, "settings-refused");
  const links = section(page, "Links").getByRole("checkbox");
  await links.click();
  await expect(page.getByRole("alert")).toContainText("Windows did not let the app");
  await expect(links).not.toBeChecked();
});

test("languages are ordered by keyboard alone", async ({ page }) => {
  await open(page, "settings");
  const list = section(page, "Languages").getByRole("list", { name: "Subtitles, best first" });
  await expect(items(list)).toHaveText([/^English/, /^German/, /^French/]);
  await control(page, "Move German up").focus();
  await page.keyboard.press("Enter");
  await expect(items(list)).toHaveText([/^German/, /^English/, /^French/]);
  await expect(section(page, "Languages").getByRole("status").filter({ hasText: "German" }))
    .toHaveText("German is now 1 of 3");
  // It cannot go further up, so the other button of the same language takes over.
  await expect(control(page, "Move German down")).toBeFocused();
  await hasVisibleFocus(page);
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(items(list)).toHaveText([/^English/, /^French/, /^German/]);
  await expect(control(page, "Move German up")).toBeFocused();
  expect((await saves(page)).at(-1)?.languages.subtitles).toEqual(["eng", "fra", "deu"]);

  await control(page, "Remove French").focus();
  await page.keyboard.press("Enter");
  await expect(items(list)).toHaveText([/^English/, /^German/]);
  await expect(control(page, "Remove German")).toBeFocused();
  const add = section(page, "Languages").getByLabel("Add a subtitle language");
  await add.selectOption("Danish");
  await expect(items(list)).toHaveText([/^English/, /^German/, /^Danish/]);
  await expect(add).toBeFocused();
});

test("ten languages are enough", async ({ page }) => {
  await open(page, "settings");
  const add = section(page, "Languages").getByLabel("Add an audio language");
  for (const [at, name] of ["Danish", "Dutch", "Finnish", "Greek", "Hindi", "Italian", "Korean",
    "Polish"].entries()) {
    await add.selectOption(name);
    await expect(items(page.getByRole("list", { name: "Audio, best first" }))).toHaveCount(at + 3);
  }
  await expect(add).toHaveCount(0);
  await expect(control(page, "Remove Polish")).toBeFocused();
});

test("filters are the same here and beside the sources", async ({ page }) => {
  await open(page, "settings");
  const filters = section(page, "Source filters for Default");
  await filters.getByLabel("Words to hide").fill("dubbed");
  // Leaving at once loses nothing.
  await visit(page, "/title/movie/m1");
  await control(page, "Filters").click();
  const dialog = page.getByRole("dialog", { name: "Source filters for Default" });
  await expect(dialog.getByLabel("Words to hide")).toHaveValue("dubbed");
  await dialog.getByLabel("Highest resolution").selectOption("1080p");
  await dialog.getByRole("link", { name: "Torrent settings" }).click();
  await expect(filters.getByLabel("Highest resolution")).toHaveValue("1080");
  await filters.getByLabel("Largest file").fill("much");
  await visit(page, "/");
  expect((await sent(page, "setFilters")).at(-1)?.filters)
    .toMatchObject({ maxResolution: 1080, maxSizeBytes: null, blockedWords: ["dubbed"] });
});

test("clearing the history asks first", async ({ page }) => {
  await open(page, "settings");
  const privacy = section(page, "Privacy");
  await privacy.getByRole("button", { name: "Clear history" }).click();
  const dialog = page.getByRole("dialog", { name: "Clear history?" });
  await expect(dialog).toContainText("Your library stays");
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await accessible(page);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await sent(page, "clearHistory")).toEqual([]);
  await privacy.getByRole("button", { name: "Clear history" }).click();
  await dialog.getByRole("button", { name: "Clear history" }).click();
  await expect(privacy.getByRole("status")).toHaveText("The history is cleared.");
  expect(await sent(page, "clearHistory")).toHaveLength(1);
});

test("deleting all data says what is lost and starts afresh", async ({ page }) => {
  await open(page, "settings");
  await section(page, "Privacy").getByRole("button", { name: "Delete all data" }).click();
  const dialog = page.getByRole("dialog", { name: "Delete all data?" });
  await expect(dialog).toContainText(
    "all profiles, addons and their links, your library, positions and settings");
  await expect(dialog.getByRole("button", { name: "Cancel" })).toBeFocused();
  await dialog.getByRole("button", { name: "Delete all data" }).click();
  const privacy = section(page, "Privacy");
  await expect(privacy.getByRole("status")).toHaveText("Deleting…");
  await expect(privacy.getByRole("button", { name: "Delete all data" })).toBeDisabled();
  await shows(page, { action: "Install an addon" });
  await expect(page).toHaveURL(/#\/$/);
  await visit(page, "/library");
  await shows(page, { text: "Nothing is saved yet" });
});

test("recent starts are listed and can be cleared", async ({ page }) => {
  await open(page, "settings");
  const starts = section(page, "Diagnostics").getByRole("table", { name: "Recent starts" });
  await expect(starts.getByRole("row")).toHaveCount(3);
  await expect(starts.getByRole("row").nth(1))
    .toContainText(/Quick Streams.*cdn\.example.*0\.8 s.*1/);
  await expect(starts.getByRole("row").nth(2)).toContainText("No picture");
  await section(page, "Privacy").getByRole("button", { name: "Clear start times" }).click();
  await expect(section(page, "Diagnostics").getByText("No starts yet")).toBeVisible();
});

test("the log is saved for the user", async ({ page }) => {
  await open(page, "settings");
  const diagnostics = section(page, "Diagnostics");
  await diagnostics.getByRole("button", { name: "Export log" }).click();
  await expect(diagnostics.getByRole("status"))
    .toHaveText("Saved as “Player log.txt” in your Downloads folder.");
});

test("about names the version, the licence and the source", async ({ page }) => {
  await open(page, "settings");
  const about = section(page, "About");
  await expect(section(page, "Updates")).toContainText("0.1.0");
  await expect(about).toContainText("GPL-3.0-or-later");
  await about.getByRole("button", { name: "Source code" }).click();
  expect((await sent(page, "openLink")).map((c) => c.target)).toEqual([{ type: "sourceCode" }]);
});

test("a section can be reached from the list", async ({ page }) => {
  await page.setViewportSize(SIZES[0]!);
  await open(page, "settings");
  await page.getByRole("navigation", { name: "Sections" }).getByRole("button", { name: "About" })
    .click();
  await expect(page.getByRole("heading", { name: "About" })).toBeInViewport();
  await expect(page.getByRole("heading", { name: "About" })).toBeFocused();
});

test("the settings fit every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "settings");
    await expect(page.getByRole("heading", { name: "Playback" })).toBeVisible();
    await fits(page);
    await page.goto("about:blank");
  }
});

test("one wrong filter does not hold up the others", async ({ page }) => {
  await open(page, "settings");
  const filters = section(page, "Source filters for Default");
  await filters.getByLabel("Largest file").fill("8");
  await filters.getByLabel("Largest file").fill("abc");
  await filters.getByLabel("Hide CAM").check();
  await visit(page, "/");
  await visit(page, "/settings");
  await expect(filters.getByLabel("Hide CAM")).toBeChecked();
  expect((await sent(page, "setFilters")).at(-1)?.filters)
    .toMatchObject({ blockedReleases: ["cam"], maxSizeBytes: null });
});
