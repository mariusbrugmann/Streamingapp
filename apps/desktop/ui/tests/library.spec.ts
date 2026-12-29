import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, hasVisibleFocus, open, posters, sent, shows,
  type ScenarioName, type Shown,
} from "./help.ts";

const states: Partial<Record<ScenarioName, Shown>> = {
  library: {
    text: ["Paper Lanterns", "1 hour 9 minutes left", "S1 E3 · Undertow", "Watched"],
    action: "Library",
  },
  "library-empty": { text: "Nothing is saved yet", action: "Find a title" },
  "library-no-matches": { text: "Glass Orchard" },
  "library-addon-gone": { text: "Paper Lanterns" },
  "home-continue": {
    text: ["Continue watching", "Paper Lanterns", "12 minutes left", "The Quiet Harbour"],
    action: "Resume Paper Lanterns",
  },
  "home-offline": {
    text: ["Paper Lanterns", "The addon could not be reached."], action: "Resume Paper Lanterns",
  },
  "detail-resume": { text: "In library", action: "Resume from 43:12" },
  "detail-watched": { text: "Watched", action: "Resume from 1:40:00" },
};

for (const [name, shown] of Object.entries(states)) {
  test(`${name} shows its message and action, and fits`, async ({ page }) => {
    await open(page, name as ScenarioName);
    await shows(page, shown);
    await accessible(page);
    for (const size of SIZES) {
      await page.setViewportSize(size);
      await fits(page);
    }
  });
}

const names = (page: Page) => posters(page).locator(".name").allTextContents();
const watching = (page: Page) => page.getByRole("region", { name: "Continue watching" });
const isPlaying = (page: Page) =>
  expect(page.getByRole("button", { name: "Pause", exact: true })).toBeVisible();

test("continue watching needs no addons", async ({ page }) => {
  await open(page, "library-addon-gone", "/");
  await expect(control(page, "Resume Paper Lanterns")).toBeVisible();
  await expect(page.getByText("Nothing is installed yet")).toBeVisible();
  await accessible(page);
});

test("filter, type and sort are kept when going back", async ({ page }) => {
  await open(page, "library");
  await expect(posters(page)).toHaveCount(7);
  const recent = await names(page);
  expect(recent[0]).toBe("Paper Lanterns");
  await page.getByLabel("Sort").selectOption("Name");
  const sorted = await names(page);
  expect(sorted).toEqual([...recent].sort((a, b) => a.localeCompare(b)));
  await page.getByLabel("Show").selectOption("Watched");
  await expect(posters(page)).toHaveCount(2);
  await page.getByLabel("Type").selectOption("Series");
  await expect(posters(page)).toHaveCount(1);
  await posters(page).first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Salt and Signal");
  await page.goBack();
  await expect(posters(page)).toHaveCount(1);
  await expect(page.getByLabel("Show")).toHaveValue("watched");
  await expect(page.getByLabel("Sort")).toHaveValue("name");
  await expect(posters(page).first()).toBeFocused();
});

test("a filter without matches can be undone", async ({ page }) => {
  await open(page, "library-no-matches");
  await page.getByLabel("Show").selectOption("Watched");
  await expect(page.getByText("No title matches")).toBeVisible();
  await accessible(page);
  await control(page, "Show everything").click();
  await expect(posters(page)).toHaveCount(2);
});

test("resume starts playing from Home in one step", async ({ page }) => {
  await open(page, "home-continue");
  await control(page, "Resume Paper Lanterns").click();
  await expect(page).toHaveURL(/#\/player$/);
  const [play, ...others] = await sent(page, "playBest");
  expect([play?.fromStart, others.length]).toEqual([false, 0]);
  await isPlaying(page);
  await expect(page.getByRole("slider", { name: "Position" })).toHaveAttribute(
    "aria-valuetext", /^43:1\d/);
});

test("resume keeps the episode", async ({ page }) => {
  await open(page, "home-continue");
  await control(page, /^Resume Nine Winters/).click();
  await expect(page.getByText("S1 E3 · Undertow")).toBeVisible();
  expect((await sent(page, "openStreamSession")).map((s) => s.videoId)).toEqual(["e1-3"]);
});

test("remove moves the focus to the next title", async ({ page }) => {
  await open(page, "home-continue");
  const row = watching(page);
  const links = row.locator("a.poster");
  await expect(links).toHaveCount(3);
  const list = await links.locator(".name").allTextContents();
  const remove = (name = "") => row.getByRole("button", { name: `Remove ${name} from` });
  await remove(list[1]).focus();
  await page.keyboard.press("Enter");
  await expect(links).toHaveCount(2);
  await expect(links.nth(1)).toBeFocused();
  await hasVisibleFocus(page);
  // The last one hands over to the one before it, and then to the page.
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(remove(list[2])).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(links).toHaveCount(1);
  await expect(links.first()).toBeFocused();
  await remove(list[0]).click();
  await expect(row).toHaveCount(0);
  await expect(page.locator("main")).toBeFocused();
});

test("buttons below a small poster keep their words whole", async ({ page }) => {
  await page.setViewportSize(SIZES[0]!);
  await open(page, "home-continue");
  const heights = await watching(page).locator(".strip").getByRole("button").evaluateAll((all) =>
    all.map((button) => button.getBoundingClientRect().height));
  expect(Math.max(...heights)).toBeLessThan(40);
});

test("the last watched title opens Home, as wide as the page", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "home-continue");
    const band = page.locator(".band");
    await expect(band.getByRole("link")).toContainText("Paper Lanterns");
    await expect(band.getByRole("button", { name: "Resume Paper Lanterns" })).toBeInViewport({ ratio: 1 });
    const box = (await band.boundingBox())!;
    expect([box.x, box.width]).toEqual([0, await page.locator("main").evaluate((m) => m.clientWidth)]);
    // Something of what follows is in sight as well.
    expect(box.height).toBeLessThan(size.height * 0.6);
  }
});

test("when the first title is removed, the next one takes its place", async ({ page }) => {
  await open(page, "home-continue");
  const band = page.locator(".band");
  await band.getByRole("button", { name: /^Remove/ }).press("Enter");
  await expect(band.getByRole("link")).toContainText("Nine Winters");
  await expect(band.getByRole("link")).toBeFocused();
  await hasVisibleFocus(page);
});

test("a very long name and a missing picture leave the band whole", async ({ page }) => {
  await open(page, "home-continue-odd");
  const band = page.locator(".band");
  await expect(band).toBeVisible();
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await fits(page);
    await expect(band.getByRole("button", { name: /^Resume/ })).toBeInViewport({ ratio: 1 });
  }
  await accessible(page);
});

test("arrow keys reach what to continue and the rows below", async ({ page }) => {
  await open(page, "home-continue");
  const links = watching(page).locator("a.poster");
  await expect(posters(page).first()).toBeVisible();
  await links.first().focus();
  await page.keyboard.press("ArrowRight");
  await expect(links.nth(1)).toBeFocused();
  // Tab goes to this title's own buttons, not to those of every title.
  await page.keyboard.press("Tab");
  await expect(watching(page).getByRole("button", { name: /^Resume/ }).nth(1)).toBeFocused();
  await links.nth(1).focus();
  await page.keyboard.press("ArrowDown");
  await expect(watching(page).locator(":focus")).toHaveCount(0);
  await expect(page.locator("a.poster:focus")).toHaveCount(1);
  await page.keyboard.press("ArrowUp");
  await expect(watching(page).locator("a.poster:focus")).toHaveCount(1);
});

test("play says where it resumes", async ({ page }) => {
  for (const [name, fromStart] of [
    ["Resume from 43:12", false], ["Start from the beginning", true],
  ] as const) {
    await open(page, "detail-resume");
    await expect(page.getByText(/^Fast/).first()).toBeVisible();
    await control(page, name).click();
    await expect(page).toHaveURL(/#\/player$/);
    expect((await sent(page, "playBest")).map((c) => c.fromStart)).toEqual([fromStart]);
    await page.goto("about:blank");
  }
});

test("stopping shows the new position on the page and in the lists", async ({ page }) => {
  await open(page, "detail-resume");
  await control(page, "Resume from 43:12").click();
  await isPlaying(page);
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("slider", { name: "Position" })).toHaveAttribute(
    "aria-valuetext", /^43:2[4-9]/);
  await page.keyboard.press("Escape");
  await expect(control(page, /^Resume from 43:2\d/)).toBeVisible();
});

test("the library button adds and removes", async ({ page }) => {
  await open(page, "detail");
  const button = page.getByRole("button", { name: "In library" });
  await expect(control(page, "Add to library")).toBeVisible();
  await control(page, "Add to library").click();
  await expect(button).toBeFocused();
  await page.getByRole("link", { name: "Library", exact: true }).click();
  await expect(posters(page)).toHaveCount(1);
  await posters(page).first().click();
  await button.click();
  await expect(control(page, "Add to library")).toBeVisible();
});

test("a film is marked as watched and back", async ({ page }) => {
  await open(page, "detail-resume");
  await control(page, "Mark as watched").click();
  await expect(control(page, "Mark as not watched")).toBeVisible();
  await expect(control(page, /^Play/)).toBeVisible();
  await expect(control(page, "Start from the beginning")).toHaveCount(0);
  await control(page, "Mark as not watched").click();
  await expect(control(page, "Mark as watched")).toBeVisible();
  expect((await sent(page, "setWatched")).map((c) => [c.videoIds, c.watched]))
    .toEqual([[["m1"], true], [["m1"], false]]);
});

const episode = (page: Page, name: RegExp) =>
  page.getByRole("region", { name: "Episodes" }).getByRole("listitem")
    .getByRole("button", { name });

test("marking a season updates every episode", async ({ page }) => {
  await open(page, "detail-watched");
  await page.getByLabel("Season").selectOption("Season 2");
  await expect(episode(page, /Watched/)).toHaveCount(0);
  await control(page, "Mark season as watched").click();
  // The one that comes out in 2999 stays as it is.
  await expect(episode(page, /Watched/)).toHaveCount(6);
  const [first, ...others] = await sent(page, "setWatched");
  expect(others).toEqual([]);
  expect(first?.videoIds).toEqual(["e2-1", "e2-2", "e2-3", "e2-4", "e2-5", "e2-7"]);
  await control(page, "Mark season as not watched").click();
  await expect(episode(page, /Watched/)).toHaveCount(0);
});

test("a whole series is marked without specials", async ({ page }) => {
  await open(page, "detail-watched");
  await control(page, "Mark series as watched").click();
  await expect(control(page, "Mark series as not watched")).toBeVisible();
  const [first] = await sent(page, "setWatched");
  expect(first?.videoIds.length).toBe(14);
  expect(first?.videoIds).not.toContain("e0-1");
});

test("one episode is marked without choosing it", async ({ page }) => {
  await open(page, "detail-watched");
  await control(page, "Mark Weather Permitting as not watched").click();
  await expect(control(page, "Mark Weather Permitting as watched")).toBeFocused();
  expect((await sent(page, "openStreamSession")).length).toBe(1);
  const marks = await sent(page, "setWatched");
  expect(marks.map((c) => [c.videoIds, c.watched])).toEqual([[["e1-2"], false]]);
});

test("marks reach a screen reader", async ({ page }) => {
  await open(page, "detail-watched");
  await expect(episode(page, /^2 Weather Permitting .*Watched/)).toBeVisible();
  await expect(episode(page, /^3 Undertow .*12 minutes left/)).toBeVisible();
  await expect(episode(page, /^4 Arrivals .*(Watched|left)/)).toHaveCount(0);
});

test("a title whose addon is gone can be removed", async ({ page }) => {
  await open(page, "library-addon-gone");
  await expect(posters(page)).toHaveCount(7);
  await page.getByRole("link", { name: /^Paper Lanterns/ }).click();
  // Also when the page is opened again, so without help from the poster.
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Paper Lanterns");
  await expect(page.getByText("Details about this title were not found.")).toBeVisible();
  await control(page, "In library").click();
  await expect(control(page, "Add to library")).toBeVisible();
  await page.getByRole("link", { name: "Library", exact: true }).click();
  await expect(posters(page)).toHaveCount(6);
});

test("a picture that does not load is tried again, or another one is shown", async ({ page }) => {
  const asked: string[] = [];
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="30"/>`;
  let isUp = false;
  await page.route("https://img.example/**", (route) => {
    const name = new URL(route.request().url()).pathname.slice(1);
    asked.push(name);
    return name === "list.svg" || (name === "slow.svg" && isUp)
      ? route.fulfill({ contentType: "image/svg+xml", body: svg }) : route.abort();
  });
  await page.clock.install();
  await open(page, "library-pictures");
  const loaded = () => page.evaluate(() =>
    [...document.querySelectorAll<HTMLImageElement>(".poster img")]
      .filter((image) => image.naturalWidth > 0).map((image) => image.src.split("/").at(-1)).sort());
  await expect.poll(loaded).toEqual(["list.svg"]);
  const tries = () => asked.filter((name) => name === "slow.svg").length;
  expect(tries()).toBe(1);
  await page.clock.fastForward(2100);
  await expect.poll(tries).toBe(2);
  isUp = true;
  // Sooner than the next try.
  await page.evaluate(() => void dispatchEvent(new Event("online")));
  await expect.poll(loaded).toEqual(["list.svg", "slow.svg"]);
  expect(tries()).toBe(3);
});
