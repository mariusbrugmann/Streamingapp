import { expect, test } from "@playwright/test";
import {
  SIZES, accessible, control, fits, hasVisibleFocus, open, posters, shows, type ScenarioName, type Shown,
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
  "search-before": { text: "Type a title to search your addons." },
  "search-no-addon": { text: "None of your addons can search", action: "Install an addon" },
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

test("search waits 300 ms and shows only the last search", async ({ page }) => {
  await page.clock.install();
  await open(page, "home");
  const box = page.getByRole("searchbox", { name: "Search" });
  await box.fill("har");
  await page.clock.runFor(200);
  await box.fill("harbour");
  await page.clock.runFor(250);
  await expect(page).toHaveURL(/#\/$/);
  await page.clock.runFor(100);
  await expect(page).toHaveURL(/#\/search\/harbour$/);
  await expect(box).toBeFocused();
  await page.clock.runFor(2000);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Results for “harbour”");
  // One step back leaves the search, however much was typed.
  await box.fill("harbour lights");
  await page.clock.runFor(400);
  await page.goBack();
  await expect(page).toHaveURL(/#\/$/);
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
  await control(page, "Remove Quick Links").click();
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
  await expect(page.getByRole("button", { name: "Play" })).toBeEnabled();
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
