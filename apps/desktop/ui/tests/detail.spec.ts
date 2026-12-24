import { expect, test, type Page } from "@playwright/test";
import {
  accessible, control, open, posters, shows, type ScenarioName, type Shown,
} from "./help.ts";

const states: Partial<Record<ScenarioName, Shown>> = {
  detail: { text: ["Paper Lanterns", "1h 52min", "Link tested"], action: /^Play/ },
  "detail-series": { text: ["The Long Table", /March 1\d, 2021/], action: /^Play/ },
  "detail-loading": { text: "Loading details" },
  "detail-failed": {
    text: ["Details about this title were not found.", "Link tested"], action: "Try again",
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
  "sources-hidden": { text: "All 3 sources are hidden", action: "Show 3 hidden" },
  "sources-none": { text: "No sources found" },
  "sources-all-failed": {
    text: ["No addon could be asked", "The addon replied with error 500."], action: /^Retry/,
  },
  "sources-unplayable": { text: "Not available in this version yet." },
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
  await expect(page.getByText("The addon did not reply in time.")).toBeVisible();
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
  await sources(page).filter({ hasText: "720p" }).getByRole("button").click();
  await expect(page).toHaveURL(/#\/player$/);
  await page.goBack();
  // The same sources are still there.
  await expect(sources(page)).toHaveCount(6, { timeout: 400 });
  await page.getByLabel(/^Quality/).selectOption("480p or lower");
  await control(page, /^Play/).click();
  await expect(page).toHaveURL(/#\/player$/);
});
