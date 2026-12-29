import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, hasVisibleFocus, open, posters, sent, shows, type ScenarioName, type Shown,
} from "./help.ts";

const unreachable = "The addon could not be reached.";
const states: Partial<Record<ScenarioName, Shown>> = {
  "start-failed": {
    text: ["The app could not start", "This app is older than its saved data."],
  },
  home: { text: ["Popular", "The Quiet Harbour"], action: "See all Popular" },
  "home-no-addons": { text: "Nothing is installed yet", action: "Install an addon" },
  "home-streams-only": { text: "Nothing to browse yet", action: "Install an addon" },
  "home-loading": { text: ["The Quiet Harbour", "New"] },
  "home-row-failed": { text: unreachable, action: "Try again" },
  "home-row-empty": { text: "The Quiet Harbour" },
  "home-all-failed": { text: unreachable, action: "Try again" },
  "home-odd-text": { text: "<b>Bold</b>" },
  discover: { text: "The Quiet Harbour" },
  "discover-no-catalogs": { text: "Nothing to browse yet", action: "Install an addon" },
  "discover-loading": { text: "Loading titles" },
  "discover-loading-more": { text: ["The Quiet Harbour", "Loading more"] },
  "discover-end": { text: "That is everything in this list." },
  "discover-empty": { text: "This list is empty." },
  "discover-error": { text: "The addon replied with error 503.", action: "Try again" },
  "search-before": { text: "Type a title to search your lists and addons." },
  "search-no-addon": {
    text: ["Nothing to search yet", "Install an addon that has lists or can search."],
    action: "Install an addon",
  },
  "search-lists-only": { text: ["In your lists", "The Quiet Harbour"] },
  "search-reading": {
    text: ["The Quiet Harbour", "Your lists are being read for the first time."],
  },
  "search-partial": { text: ["The Quiet Harbour", "Still searching 2 lists"] },
  "search-none": { text: "Nothing found for “harbour”" },
  "search-some-failed": { text: ["The Quiet Harbour", unreachable], action: "Try again" },
  "search-all-failed": { text: ["No addon could be searched", unreachable], action: "Try again" },
};

for (const [name, shown] of Object.entries(states)) {
  test(`${name} shows its message and action`, async ({ page }) => {
    await open(page, name as ScenarioName);
    await shows(page, shown);
    await accessible(page);
  });
}

test("an empty row is hidden", async ({ page }) => {
  await open(page, "home-row-empty");
  await expect(page.getByRole("region")).toHaveCount(2);
});

test("a failed row can be tried again without touching the others", async ({ page }) => {
  await open(page, "home-row-failed");
  await expect(posters(page.getByRole("region").nth(1))).not.toHaveCount(0);
  await control(page, "Try again").click();
  await expect(page.getByText(unreachable)).toHaveCount(0);
  await expect(posters(page.getByRole("region").first())).not.toHaveCount(0);
});

const box = (page: Page) => page.getByRole("searchbox", { name: "Search" });
const inLists = (page: Page) => page.getByRole("region", { name: "In your lists" });

test("finds titles while typing", async ({ page }) => {
  await open(page, "home");
  await box(page).pressSequentially("s");
  await expect(page).toHaveURL(/#\/$/);
  await box(page).pressSequentially("m");
  await expect(posters(inLists(page)).first()).toContainText("Small Hours");
  await expect(box(page)).toBeFocused();
  await box(page).pressSequentially("all ho");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Results for “small ho”");
  await expect(posters(inLists(page))).toHaveCount(3);
  // One step back leaves the search, however much was typed.
  await page.goBack();
  await expect(page).toHaveURL(/#\/$/);
  await expect(box(page)).toHaveValue("");
});

test("one letter is too short", async ({ page }) => {
  await open(page, "home", "/search/ha");
  await expect(posters(inLists(page)).first()).toBeVisible();
  await box(page).press("End");
  await box(page).press("Backspace");
  await expect(page.getByText("Type one more letter.")).toBeVisible();
  await box(page).press("Backspace");
  await expect(page.getByText("Type a title to search")).toBeVisible();
});

test("asks addons when typing pauses", async ({ page }) => {
  await page.clock.install();
  await open(page, "home");
  for (const text of ["ha", "har", "harb", "harbour"]) {
    await box(page).fill(text);
    await page.clock.runFor(300);
  }
  await expect(posters(inLists(page)).first()).toBeVisible();
  expect(await sent(page, "search")).toEqual([]);
  await page.clock.runFor(110);
  await expect.poll(async () => (await sent(page, "search")).map((s) => s.text)).toEqual(["harbour"]);
  await page.clock.runFor(2000);
  expect(await sent(page, "search")).toHaveLength(1);
});

test("a letter taken back in time changes nothing", async ({ page }) => {
  await open(page, "home", "/search/the");
  const fromAddons = page.getByRole("region").nth(1);
  await expect(fromAddons).toBeVisible();
  await box(page).press("End");
  await box(page).pressSequentially("m");
  await expect(fromAddons).toHaveCount(0);
  await box(page).press("Backspace");
  await expect(fromAddons).toBeVisible();
  await page.waitForTimeout(500);
  expect(await sent(page, "search")).toHaveLength(1);
});

test("an old answer never replaces a new one", async ({ page }) => {
  await open(page, "search-slow-answer");
  await box(page).fill("sm");
  await expect(page).toHaveURL(/search\/sm$/);
  await box(page).fill("paper");
  await expect(posters(inLists(page)).first()).toContainText("Paper Lanterns");
  await page.waitForTimeout(800);
  await expect(posters(inLists(page)).first()).toContainText("Paper Lanterns");
});

test("titles appear once", async ({ page }) => {
  await open(page, "search-partial");
  await expect(page.getByText("Still searching 2 lists")).toBeVisible();
  const links = page.locator('main a[href="#/title/movie/m0"]');
  await expect(links).toHaveCount(1);
  await expect(inLists(page).locator('a[href="#/title/movie/m0"]')).toHaveCount(1);
  await expect(page.getByRole("region")).toHaveCount(2);
});

test("focus stays when more arrives", async ({ page }) => {
  await open(page, "search-reading");
  await expect(posters(inLists(page))).toHaveCount(1);
  const first = posters(inLists(page)).first();
  await first.focus();
  await expect(page.getByText("Your lists are being read")).toBeVisible();
  await expect(posters(inLists(page))).toHaveCount(3);
  await expect(page.getByText("Your lists are being read")).toHaveCount(0);
  await expect(first).toBeFocused();
});

test("a film from a list opens, and going back finds it again", async ({ page }) => {
  await open(page, "home", "/search/quiet");
  const second = posters(inLists(page)).nth(1);
  await expect(second).toBeVisible();
  await expect.poll(async () => (await sent(page, "search")).length).toBe(1);
  await second.press("Enter");
  await expect(page).toHaveURL(/title\/movie\/m24$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("The Quiet Harbour 2");
  await page.goBack();
  await expect(second).toBeFocused();
  // The addons are not asked again.
  await page.waitForTimeout(500);
  expect(await sent(page, "search")).toHaveLength(1);
});

test("search works by keyboard at every size", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "home");
    await box(page).focus();
    await page.keyboard.type("the");
    const titles = posters(inLists(page));
    await expect(titles.nth(3)).toBeVisible();
    const below = posters(page.getByRole("region").nth(1));
    await expect(below.first()).toBeVisible();
    for (let n = 0; n < 8 && !(await titles.first().evaluate((a) => a === document.activeElement)); n++) {
      await page.keyboard.press("Tab");
    }
    await expect(titles.first()).toBeFocused();
    await hasVisibleFocus(page);
    await page.keyboard.press("ArrowRight");
    await expect(titles.nth(1)).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(below.and(page.locator(":focus"))).toHaveCount(1);
    await fits(page);
  }
});

test("the same search asks again after addons have changed", async ({ page }) => {
  await open(page, "home", "/search/harbour");
  const result = page.getByRole("region").first();
  await expect(result).toBeVisible();
  await expect(page.getByText("Still searching")).toHaveCount(0);
  await page.getByRole("link", { name: "Addons", exact: true }).click();
  await page.goBack();
  await expect(result).toBeVisible();
  await expect(page.getByText("Still searching")).toHaveCount(0, { timeout: 1 });
  await page.getByRole("link", { name: "Addons", exact: true }).click();
  await control(page, "More for Quick Links").click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Remove" }).click();
  await expect(page.getByText("Quick Links")).toHaveCount(0);
  await page.goBack();
  await expect(page.getByText("Still searching")).toBeVisible();
});

test("discover changes list and genre and loads more", async ({ page }) => {
  await open(page, "discover");
  const titles = posters(page);
  await expect(titles.nth(23)).toBeAttached();
  await titles.nth(23).scrollIntoViewIfNeeded();
  await expect(titles.nth(40)).toBeAttached();
  await page.getByLabel("Genre").selectOption("Comedy");
  await expect(titles.first()).toBeVisible();
  await page.getByLabel("Type").selectOption("series");
  await expect(page).toHaveURL(/series\/shows$/);
  await page.getByLabel("Type").selectOption("movie");
  await page.getByLabel("List").selectOption({ label: "Festival picks (Test Library)" });
  await expect(page.getByLabel("Genre")).toHaveValue("Drama");
});

test("addon text is shown as text", async ({ page }) => {
  await open(page, "home-odd-text");
  await expect(page.getByText("<b>Bold</b>").first()).toBeVisible();
  await expect(page.getByText("مدينة الملح").first()).toBeVisible();
  await fits(page);
  await open(page, "detail-odd-text");
  await expect(page.getByText("UnbreakableUnbreakable").first()).toBeVisible();
  await fits(page);
  expect(await page.evaluate(() => "hacked" in window)).toBe(false);
});

test("a broken poster shows the title", async ({ page }) => {
  await open(page, "home-odd-text");
  const poster = page.getByRole("link", { name: /Glass Orchard/ }).first();
  await expect(poster.getByRole("img")).toHaveCount(0);
  await expect(poster.getByText("Glass Orchard")).toHaveCount(2);
});

test("browse to Play using only the keyboard", async ({ page }) => {
  await open(page, "home");
  await expect(page.getByRole("link", { name: /The Quiet Harbour/ })).toBeVisible();
  const at = page.locator(":focus");
  for (let n = 0; n < 20 && !(await at.getAttribute("href"))?.startsWith("#/title"); n++) {
    await page.keyboard.press("Tab");
    await hasVisibleFocus(page);
  }
  await page.keyboard.press("ArrowRight");
  await hasVisibleFocus(page);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowUp");
  await expect(at).toHaveAccessibleName(/Paper Lanterns/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Paper Lanterns");
  await expect(page.getByRole("button", { name: "Play", exact: true })).toBeEnabled();
  for (let n = 0; n < 20 && !(await at.textContent())?.startsWith("Play"); n++) {
    await page.keyboard.press("Tab");
    await hasVisibleFocus(page);
  }
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/player$/);
});

test("back restores scroll and focus", async ({ page }) => {
  await open(page, "home");
  const row = page.getByRole("region").nth(3);
  const poster = row.getByRole("link", { name: /Kite Weather|Northbound|Low Tide/ }).first();
  await poster.focus();
  const before = await poster.boundingBox();
  const href = await poster.getAttribute("href");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/title/);
  await page.goBack();
  await expect(page.locator(":focus")).toHaveAttribute("href", href!);
  expect(await page.locator(":focus").boundingBox()).toEqual(before);

  await open(page, "discover");
  const titles = posters(page);
  await titles.nth(20).scrollIntoViewIfNeeded();
  await expect(titles.nth(40)).toBeAttached();
  await titles.nth(38).focus();
  const deep = await titles.nth(38).boundingBox();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#\/title/);
  await page.goBack();
  await expect(titles.nth(38)).toBeFocused();
  expect(await titles.nth(38).boundingBox()).toEqual(deep);
});

test("no page scrolls sideways", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    for (const name of ["home", "discover", "search-partial", "detail-series"] as const) {
      await open(page, name);
      await expect(posters(page).or(page.getByLabel("Season")).first()).toBeVisible();
      await fits(page);
    }
  }
});
