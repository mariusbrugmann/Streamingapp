import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, open, posters, sent, shows, type ScenarioName, type Shown,
} from "./help.ts";

const states: Partial<Record<ScenarioName, Shown>> = {
  detail: { text: ["Paper Lanterns", "1h 52min", /^Fast/], action: /^Play/ },
  "detail-series": { text: ["The Long Table", /March 1\d, 2021/], action: /^Play/ },
  "detail-loading": { text: "Loading details" },
  "detail-failed": {
    text: ["Details about this title were not found.", /^Fast/], action: "Try again",
  },
  "detail-unreleased": { text: [/Not released until .*2999/, "No sources found"] },
  "detail-no-date": { text: "Date unknown", action: /^Play/ },
  "detail-odd-text": { text: "<b>Bold</b>" },
  "sources-no-addons": {
    text: "None of your addons offer sources", action: "Install an addon",
  },
  "sources-unsupported": { text: "None of your addons cover this title" },
  "sources-finding": { text: ["Finding sources", "Waiting"], action: /^Play/ },
  "sources-streaming": { text: ["1080p", "Waiting"], action: /^Play/ },
  "sources-timeout": { text: ["1080p", "The addon did not reply in time."], action: /^Retry/ },
  "sources-enough": { text: "Enough good sources found", action: "Load the rest" },
  "sources-hidden": { text: "All 3 sources are hidden", action: "Edit filters" },
  "filters-set": { text: ["1080p", "6 found"], action: "Show 3 hidden" },
  "sources-none": { text: "No sources found" },
  "sources-all-failed": {
    text: ["No addon could be asked", "The addon replied with error 500."], action: /^Retry/,
  },
  "sources-status": {
    text: ["Fast", "Fast, 12 people have it", "Slow, 1 person has it", "Testing", "Not tested",
      "No answer yet, 0 people have it", "Does not work"],
  },
  "sources-unplayable": { text: "Usenet sources are not supported." },
};

for (const [name, shown] of Object.entries(states)) {
  test(`${name} shows its message and action`, async ({ page }) => {
    await open(page, name as ScenarioName);
    await shows(page, shown);
    await accessible(page);
  });
}

const sources = (page: Page) => page.getByRole("list", { name: "Sources" }).getByRole("listitem");

test("details already known are shown while the rest loads", async ({ page }) => {
  await open(page, "detail-loading", "/");
  await page.getByRole("link", { name: /The Quiet Harbour/ }).first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("The Quiet Harbour");
  await expect(page.getByText("Loading details")).toBeVisible();
});

test("a source does not move under the pointer or focus", async ({ page }) => {
  for (const hold of ["pointer", "focus"]) {
    await open(page, "detail");
    // The one above it changes as well when the second addon answers.
    const first = sources(page).nth(1);
    await expect(first).toBeVisible();
    await (hold === "pointer" ? first.hover() : first.getByRole("button").first().focus());
    const before = await first.boundingBox();
    const text = await first.textContent();
    const count = await sources(page).count();
    const more = page.getByRole("button", { name: /Show \d new source/ });
    await expect(more).toBeVisible();
    expect(await sources(page).count()).toBe(count);
    expect(await first.boundingBox()).toEqual(before);
    expect(await first.textContent()).toBe(text);
    if (hold === "pointer") await page.mouse.move(5, 300);
    else await more.press("Enter");
    await expect(sources(page)).toHaveCount(6);
    await expect(more).toHaveCount(0);
    await page.goto("about:blank");
  }
});

test("what matters most about a source is never cut off", async ({ page }) => {
  for (const { width, height } of [{ width: 960, height: 600 }, { width: 1280, height: 720 }]) {
    await page.setViewportSize({ width, height });
    await open(page, "detail");
    const first = sources(page).first();
    await expect(first).toContainText("Slow Links");
    const card = (await first.boundingBox())!;
    for (const text of ["HEVC", "4.5 GB", "Ready at its host"]) {
      const part = (await first.getByText(text).boundingBox())!;
      expect(part.x + part.width, text).toBeLessThanOrEqual(card.x + card.width);
    }
  }
});

test("a source opens for the rest, and plays with one click", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  const first = sources(page).first();
  const height = (await first.boundingBox())!.height;
  expect(height).toBeLessThan(75);
  const row = first.getByRole("button", { name: /HEVC/ });
  await expect(row).toHaveAttribute("aria-expanded", "false");
  await expect(first.getByText("WEB-DL")).toBeHidden();
  await row.click();
  await expect(row).toHaveAttribute("aria-expanded", "true");
  await expect(first.getByText("WEB-DL")).toBeVisible();
  await expect(first.getByRole("button", { name: /^Test / })).toBeVisible();
  await accessible(page);
  await fits(page);
  expect(await sent(page, "playStream")).toEqual([]);
  await first.getByRole("button", { name: /^Play / }).click();
  await expect(page).toHaveURL(/#\/player$/);
  expect(await sent(page, "playStream")).toHaveLength(1);
});

test("one line says what the addons answered, and opens", async ({ page }) => {
  const asked = page.getByRole("list", { name: "Addons asked" });
  await open(page, "sources-finding");
  await expect(asked).toBeHidden();
  await page.getByRole("button", { name: "Waiting for 2 addons" }).click();
  await expect(asked.getByRole("listitem")).toHaveCount(2);
  await accessible(page);
  // A failed one is named at once. With nothing else to see, all of them are.
  await open(page, "sources-timeout");
  await expect(page.getByRole("button", { name: /^Slow Links: The addon did not/ })).toBeVisible();
  await expect(asked).toBeHidden();
  await open(page, "sources-all-failed");
  await expect(asked).toBeVisible();
});

test("a picture that cannot be loaded leaves no hole", async ({ page }) => {
  await open(page, "detail");
  const title = page.getByRole("heading", { level: 1 });
  const art = page.locator(".artwork");
  await expect(art).toBeVisible();
  expect((await title.boundingBox())!.y).toBeGreaterThan(250);
  await art.locator("img").evaluate((image) => image.dispatchEvent(new Event("error")));
  await expect(art).toBeHidden();
  expect((await title.boundingBox())!.y).toBeLessThan(120);
});

test("Play stays where it is once the details are there", async ({ page }) => {
  const place = async (scenario: ScenarioName) => {
    await open(page, scenario);
    await expect(control(page, /^Play$/)).toBeVisible();
    return (await page.locator(".about h1").boundingBox())!.y;
  };
  const before = await place("detail-loading");
  await page.goto("about:blank");
  await place("detail");
  await expect(page.getByText("1h 52min")).toBeVisible();
  expect((await page.locator(".about h1").boundingBox())!.y).toBe(before);
});

test("Play is in sight below the picture", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "detail-series");
    await expect(control(page, "Play")).toBeInViewport({ ratio: 1 });
  }
});

test("sources can be sorted, filtered and shown when hidden", async ({ page }) => {
  await open(page, "detail");
  await expect(sources(page)).toHaveCount(6);
  await page.getByLabel("Sort").selectOption("Quality");
  await expect(sources(page).first()).toContainText("2160p");
  await page.getByLabel("Sort").selectOption("Size");
  await expect(sources(page).first()).toContainText("2160p");
  await page.getByLabel("From").selectOption("Slow Links");
  // Three of its own and one that both addons have.
  await expect(sources(page)).toHaveCount(4);
  await open(page, "sources-hidden");
  await expect(sources(page)).toHaveCount(0);
  await control(page, "Show 3 hidden").click();
  await expect(sources(page)).toHaveCount(3);
  await expect(sources(page).first()).toContainText("Hidden by: File size");
});

test("an addon that failed can be asked again", async ({ page }) => {
  await open(page, "sources-timeout");
  await control(page, "Retry Slow Links").click();
  await expect(sources(page)).toHaveCount(6);
  await open(page, "sources-enough");
  await control(page, "Load the rest").click();
  await expect(sources(page)).toHaveCount(6);
});

test("details found by trying again bring the first episode and its sources", async ({ page }) => {
  await open(page, "detail-failed", "/title/series/s2");
  await expect(page.getByText("No sources found")).toBeVisible();
  await control(page, "Try again").click();
  await expect(page.getByText("S1 E1 The Long Table")).toBeVisible();
  await expect(sources(page)).toHaveCount(6);
  await expect(control(page, /^Play$/)).toBeEnabled();
});

test("copied diagnostics hold no link", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page, "sources-timeout");
  await expect(page.getByRole("button", { name: /did not reply in time/ })).toBeVisible();
  await control(page, "Copy report").click();
  await expect(page.getByText("Copied")).toBeVisible();
  const text = await page.evaluate(() => navigator.clipboard.readText());
  expect(text).toContain("quick.example");
  expect(text).toContain("timeout");
  expect(text).toMatch(/\d+ ms/);
  expect(text).not.toContain("://");
  expect(text).not.toContain("manifest.json");
});

test("choosing an episode asks for its sources and keeps one step back", async ({ page }) => {
  await open(page, "detail-series", "/");
  await posters(page.getByRole("region").nth(2)).first().click();
  await page.getByLabel("Season").selectOption("Season 2");
  await page.getByRole("button", { name: /Undertow .*2023/ }).click();
  await expect(page).toHaveURL(/\/e2-3$/);
  await expect(page.getByRole("button", { name: /Undertow .*2023/ })).toHaveAttribute(
    "aria-pressed", "true",
  );
  await expect(page.getByText(/Undertow/).first()).toBeVisible();
  await page.getByLabel("Season").selectOption("Specials");
  await expect(page.getByRole("button", { name: /Behind the scenes December/ })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/#\/$/);
});

test("Play works while sources are still being found", async ({ page }) => {
  await open(page, "sources-streaming");
  await control(page, /^Play/).click();
  await expect(page).toHaveURL(/#\/player$/);
  await open(page, "sources-finding");
  await control(page, /^Play/).click();
  await expect(page).toHaveURL(/#\/player$/);
});

test("Play says why it cannot start", async ({ page }) => {
  await open(page, "sources-unplayable");
  await expect(page.getByRole("button", { name: /^Play/ })).toBeDisabled();
  await expect(page.getByText("None of these sources can be played")).toBeVisible();
  await expect(sources(page).getByRole("button")).toHaveCount(0);
});

test("a chosen source or quality starts playing", async ({ page }) => {
  await open(page, "detail");
  await expect(sources(page)).toHaveCount(6);
  await sources(page).filter({ hasText: "720p" }).getByRole("button").first().click();
  await expect(page).toHaveURL(/#\/player$/);
  await page.goBack();
  // The same sources are still there.
  await expect(sources(page)).toHaveCount(6, { timeout: 400 });
  await page.getByLabel(/^Quality/).selectOption("480p or lower");
  await control(page, /^Play/).click();
  await expect(page).toHaveURL(/#\/player$/);
});

const filters = (page: Page) => page.getByRole("dialog", { name: "Source filters for Default" });
const lastFilters = async (page: Page) => (await sent(page, "setFilters")).at(-1)?.filters;

test("filters apply without closing the page", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await control(page, "Filters").click();
  const dialog = filters(page);
  await expect(dialog.getByText("None of the 6 sources is hidden.")).toBeVisible();
  await accessible(page);
  await dialog.getByLabel("Highest resolution").selectOption("1080p");
  await expect(dialog.getByText("2 of 6 sources are hidden.")).toBeVisible();
  await dialog.getByLabel("Largest file").fill("4,3");
  await expect(dialog.getByText("4 of 6 sources are hidden.")).toBeVisible();
  await dialog.getByLabel("Add a language").selectOption("German");
  await dialog.getByLabel("Hide CAM").check();
  await dialog.getByLabel("Words to hide").fill("dubbed, 480p");
  await expect(dialog.getByText("5 of 6 sources are hidden.")).toBeVisible();
  expect(await lastFilters(page)).toMatchObject({
    maxResolution: 1080, maxSizeBytes: 4_300_000_000, languages: ["deu"], blockedReleases: ["cam"],
    blockedWords: ["dubbed", "480p"], minMbps: null, hdr: "any",
  });
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(control(page, "Filters")).toBeFocused();
  await expect(sources(page)).toHaveCount(1);
  expect((await sent(page, "openStreamSession")).length).toBe(1);

  // They are still there the next time, and can all be removed at once.
  await control(page, "Filters").click();
  await expect(dialog.getByLabel("Largest file")).toHaveValue("4.3");
  await expect(dialog.getByRole("button", { name: "Remove German" })).toBeVisible();
  await dialog.getByRole("button", { name: "Clear all" }).click();
  await expect(dialog.getByText("None of the 6 sources is hidden.")).toBeVisible();
  await expect(dialog.getByLabel("Words to hide")).toHaveValue("");
  await expect(dialog.getByLabel("Hide CAM")).not.toBeChecked();
});

test("wrong limits are explained beside the field", async ({ page }) => {
  await open(page, "filters-set");
  await control(page, "Filters").click();
  const dialog = filters(page);
  const lowest = dialog.getByLabel("Lowest resolution");
  await expect(dialog.getByLabel("Highest resolution")).toHaveValue("1080");
  await lowest.selectOption("4K");
  await expect(lowest).toHaveAccessibleDescription("This is above the highest.");
  await expect(lowest).toHaveAttribute("aria-invalid", "true");
  await dialog.getByLabel("Lowest bitrate").fill("20");
  await dialog.getByLabel("Highest bitrate").fill("5");
  await expect(dialog.getByLabel("Lowest bitrate")).toHaveAccessibleDescription(
    "This is above the highest.");
  for (const wrong of ["much", "0", "-3"]) {
    await dialog.getByLabel("Largest file").fill(wrong);
    await expect(dialog.getByLabel("Largest file")).toHaveAccessibleDescription(
      "Type a number above zero, or nothing.");
  }
  await accessible(page);
  await page.waitForTimeout(600);
  expect(await sent(page, "setFilters")).toEqual([]);
  await lowest.selectOption("720p");
  await dialog.getByLabel("Largest file").fill("");
  await dialog.getByLabel("Highest bitrate").fill("");
  await expect.poll(() => lastFilters(page)).toMatchObject({
    minResolution: 720, maxResolution: 1080, minMbps: 20,
  });
});

test("closing the filters keeps what was typed last", async ({ page }) => {
  await open(page, "detail");
  await control(page, "Filters").click();
  await filters(page).getByLabel("Words to hide").fill("dubbed");
  await page.keyboard.press("Escape");
  await expect(filters(page)).toHaveCount(0);
  expect((await lastFilters(page))?.blockedWords).toEqual(["dubbed"]);
});

test("filters can be changed when they hide everything", async ({ page }) => {
  await open(page, "sources-hidden");
  await control(page, "Edit filters").click();
  await expect(filters(page).getByText("All 3 sources are hidden.")).toBeVisible();
});

test("the filters fit every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "filters-set");
    await control(page, "Filters").click();
    await fits(page);
    await expect(filters(page).getByRole("button", { name: "Done" })).toBeInViewport({ ratio: 1 });
    await page.goto("about:blank");
  }
});

test("a film that only a list knows can be played", async ({ page }) => {
  await open(page, "detail-from-list");
  await expect(page.getByText("Only its list knows this title, so there are no details.")).toBeVisible();
  await expect(control(page, /^Play/)).toBeEnabled();
  await accessible(page);
});

test("details that could not be loaded can be asked for again", async ({ page }) => {
  await open(page, "detail-incomplete");
  await expect(page.getByText("The details could not be loaded now.")).toBeVisible();
  await expect(page.getByText("Only its list knows", { exact: false })).toHaveCount(0);
  await expect(control(page, /^Play/)).toBeEnabled();
  await accessible(page);
  await control(page, "Try again").click();
  await expect.poll(async () => (await sent(page, "getMeta")).length).toBe(2);
});
