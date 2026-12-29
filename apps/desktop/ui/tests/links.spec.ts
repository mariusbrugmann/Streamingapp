import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, control, fits, hasVisibleFocus, open, sent } from "./help.ts";

const EMBED = "https://www.youtube-nocookie.com/embed/";

test.beforeEach(({ page }) => page.route(`${EMBED}**`, (route) =>
  route.fulfill({ contentType: "text/html", body: "<title>Video</title><button>Play</button>" })));

const sourceItem = (page: Page, text: string) =>
  page.getByRole("list", { name: "Sources" }).getByRole("listitem").filter({ hasText: text });
/** What starts it. */
const source = (page: Page, text: string) =>
  sourceItem(page, text).getByRole("button", { name: /^(Play|Open) / });

test("a web link names its site before it opens in the browser", async ({ page }) => {
  await open(page, "sources-links");
  const shop = source(page, "Shop");
  await expect(sourceItem(page, "Shop")).toContainText("Opens shop.example");
  await shop.click();
  const dialog = page.getByRole("dialog", { name: "Open a web page?" });
  await expect(dialog).toContainText("shop.example");
  await accessible(page);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await sent(page, "openLink")).toEqual([]);
  await shop.click();
  await dialog.getByRole("button", { name: "Open in browser" }).click();
  await expect(dialog).toHaveCount(0);
  expect((await sent(page, "openLink")).map(({ target }) => target.type)).toEqual(["stream"]);
  expect(await sent(page, "playStream")).toEqual([]);
});

test("a YouTube source plays on YouTube's own player", async ({ page }) => {
  await open(page, "sources-links");
  const video = source(page, "On YouTube");
  await video.focus();
  await page.keyboard.press("Enter");
  const frame = page.locator("iframe");
  await expect(frame).toHaveAttribute("title", "Paper Lanterns");
  await expect(frame).toHaveAttribute("src", `${EMBED}aaaaaaaaaaa?autoplay=1&fs=0&rel=0`);
  expect((await sent(page, "stop")).length).toBeGreaterThan(0);
  await accessible(page);

  for (const name of ["Back", "Fullscreen", "Open in browser"]) {
    await page.keyboard.press("Tab");
    await expect(control(page, name)).toBeFocused();
    await hasVisibleFocus(page);
  }
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await sent(page, "openLink")).at(-1)?.target)
    .toEqual({ type: "youtube", id: "aaaaaaaaaaa" });

  await control(page, "Fullscreen").click();
  await control(page, "Leave fullscreen").click();
  await control(page, "Back").click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Paper Lanterns");
  await expect(video).toBeFocused();
});

test("Play offers YouTube when there is nothing else", async ({ page }) => {
  await open(page, "youtube-only");
  await control(page, "Play on YouTube").click();
  await expect(page.locator("iframe")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(control(page, "Play on YouTube")).toBeVisible();
  expect(await sent(page, "playBest")).toEqual([]);
});

test("YouTube replaces what is playing", async ({ page }) => {
  await open(page, "sources-links");
  await control(page, /^Play$/).click();
  await expect(control(page, "Pause")).toBeVisible();
  await control(page, "Sources").click();
  await source(page, "On YouTube").click();
  await expect(page.locator("iframe")).toBeVisible();
  expect((await sent(page, "stop")).length).toBeGreaterThan(0);
  await control(page, "Back").click();
  await expect(page).toHaveURL(/#\/title\/movie\/m1$/);
});

test("trailers and links of a title can be opened", async ({ page }) => {
  await open(page, "sources-links");
  await control(page, "Official site").click();
  const dialog = page.getByRole("dialog", { name: "Open a web page?" });
  await expect(dialog).toContainText("film.example");
  await dialog.getByRole("button", { name: "Open in browser" }).click();
  await expect.poll(async () => (await sent(page, "openLink")).at(-1)?.target)
    .toEqual({ type: "details", metaKind: "movie", metaId: "m1", index: 1 });
  // It leads nowhere outside the app.
  await expect(page.getByText("Ada Winterbourne link")).toHaveCount(0);
  await control(page, "Trailer 2").click();
  await expect(page.locator("iframe")).toHaveAttribute("src", new RegExp(`${EMBED}ccccccccccc`));
});

test("a wrong address shows no frame", async ({ page }) => {
  await open(page, "sources-links", "/youtube/..%2Fevil/Name");
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0);
});

for (const size of SIZES) {
  test(`YouTube and links fit at ${size.width}×${size.height}`, async ({ page }) => {
    await page.setViewportSize(size);
    await open(page, "sources-links");
    await expect(source(page, "Shop")).toBeVisible();
    await fits(page);
    await control(page, "Trailer").click();
    await expect(page.locator("iframe")).toBeVisible();
    await fits(page);
  });
}

test("a link from the browser is offered, and installed only when asked to", async ({ page }) => {
  await open(page, "link-received");
  const dialog = page.getByRole("dialog", { name: "Install an addon" });
  const install = dialog.getByRole("button", { name: "Install", exact: true });
  await expect(install).toBeVisible();
  await accessible(page);
  expect((await sent(page, "inspectAddon")).map(({ target }) => target))
    .toEqual([{ type: "text", text: "stremio://new.example/manifest.json" }]);
  expect(await sent(page, "installAddon")).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await sent(page, "dismissLink")).toHaveLength(1);
  expect(await sent(page, "installAddon")).toEqual([]);
});

test("a link from the browser can be installed", async ({ page }) => {
  await open(page, "link-received");
  const dialog = page.getByRole("dialog", { name: "Install an addon" });
  await dialog.getByRole("button", { name: "Install", exact: true }).click();
  await expect(dialog).toContainText("is installed");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toHaveCount(0);
});

test("a link from the browser waits until the player is left", async ({ page }) => {
  await open(page, "link-while-watching");
  await expect(control(page, "Back")).toBeVisible();
  const dialog = page.getByRole("dialog", { name: "Install an addon" });
  await expect(dialog).toHaveCount(0);
  expect(await sent(page, "inspectAddon")).toEqual([]);
  await page.evaluate(() => void (location.hash = "/"));
  await expect(dialog).toBeVisible();
});
