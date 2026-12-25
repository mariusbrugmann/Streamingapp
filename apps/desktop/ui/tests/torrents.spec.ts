import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, control, fits, hasVisibleFocus, open, sent, shows } from "./help.ts";

const NOTICE = "While you watch, the video is also uploaded to other people, and everyone sharing "
  + "it can see your IP address. Some networks and countries restrict this. You are responsible "
  + "for what you play.";

const notice = (page: Page) => page.getByRole("dialog", { name: "Torrents work differently" });
const sources = (page: Page) => page.getByRole("list", { name: "Sources", exact: true });
const pick = (page: Page, name: string) =>
  sources(page).getByRole("button").filter({ hasText: name }).first().click();
const answers = async (page: Page) => (await sent(page, "answerTorrentNotice")).map((c) => c.accept);

test("picking a torrent asks first", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await sources(page).getByRole("button").filter({ hasText: "48 seeders" }).press("Enter");
  await expect(notice(page).getByText(NOTICE)).toBeVisible();
  await expect(control(page, "Keep torrents off")).toBeFocused();
  await hasVisibleFocus(page);
  await accessible(page);
  expect(await answers(page)).toEqual([]);
});

test("Use torrents plays it, and is asked once", async ({ page }) => {
  await open(page, "sources-torrents");
  await pick(page, "120 seeders");
  await control(page, "Use torrents").click();
  await expect(notice(page)).toHaveCount(0);
  await expect(control(page, "Pause")).toBeVisible();
  await control(page, "Sources").click();
  await pick(page, "3 seeders");
  await expect(page.getByText(/^Changing source/)).toBeVisible();
  await expect(notice(page)).toHaveCount(0);
  expect(await answers(page)).toEqual([true]);
});

test("Keep torrents off hides them", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await pick(page, "48 seeders");
  await control(page, "Keep torrents off").click();
  await shows(page, { text: "Torrents are turned off.", action: "Back to sources" });
  await control(page, "Back to sources").click();
  await control(page, "Show 1 hidden").click();
  await expect(sources(page).getByText("Hidden by: Torrents are off")).toBeVisible();
  expect(await answers(page)).toEqual([false]);
});

test("closing the notice answers nothing", async ({ page }) => {
  await open(page, "sources-torrents");
  for (const close of ["Escape", "Cancel"]) {
    await pick(page, "120 seeders");
    await expect(notice(page)).toBeVisible();
    if (close === "Escape") await page.keyboard.press("Escape");
    else await notice(page).getByRole("button", { name: "Cancel" }).click();
    await expect(notice(page)).toHaveCount(0);
    await expect(sources(page)).toBeVisible();
  }
  expect(await answers(page)).toEqual([]);
});

test("Play asks when there are only torrents", async ({ page }) => {
  await open(page, "sources-torrents");
  await expect(page.getByText("Only torrents were found.")).toBeVisible();
  await control(page, /^Play/).click();
  await expect(notice(page)).toBeVisible();
  await control(page, "Use torrents").click();
  await expect(control(page, "Pause")).toBeVisible();
});

test("the video goes on behind the notice", async ({ page }) => {
  await open(page, "player-asked-meanwhile");
  await expect(notice(page)).toBeVisible();
  const position = page.locator('[role="slider"][aria-label="Position"]');
  const before = await position.getAttribute("aria-valuenow");
  await expect(position).not.toHaveAttribute("aria-valuenow", before!);
  await page.keyboard.press("Escape");
  await expect(notice(page)).toHaveCount(0);
  await expect(control(page, "Pause")).toBeVisible();
  expect((await sent(page, "stop")).length).toBe(0);
  expect((await sent(page, "dismissTorrentNotice")).length).toBe(1);
});

test("a torrent says whom it has found", async ({ page }) => {
  await open(page, "player-peers");
  await shows(page, { text: ["Opening the video", "Looking for peers"], action: "Cancel" });
  await accessible(page);
  await open(page, "torrents-on");
  await control(page, /^Play/).click();
  await expect(page.getByText("3 peers, 1.2 MB/s")).toBeVisible();
  // Speeds change every second, so only the first people are announced.
  const status = page.getByRole("status").filter({ hasText: "Opening the video" });
  await expect(status).toContainText("Peers found");
  await expect(status).not.toContainText("MB/s");
});

test("activity is shown with the sources", async ({ page }) => {
  await open(page, "player-torrent");
  await control(page, "Sources").click();
  await expect(page.getByText("3 peers, 1.2 MB/s down, 40 kB/s up")).toBeVisible();
  await accessible(page);
});

const settings = (page: Page) => page.getByRole("dialog", { name: "Filters" });
const lastSettings = async (page: Page) =>
  (await sent(page, "updateSettings")).at(-1)?.settings.torrents;

test("torrents can be set up beside the filters", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await control(page, "Filters").click();
  const dialog = settings(page);
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("ask");
  await dialog.getByLabel("Use torrents").selectOption("Off");
  await expect(dialog.getByText("1 of 6 sources is hidden.")).toBeVisible();
  await dialog.getByLabel("Upload limit").fill("");
  await dialog.getByLabel("Disk space").fill("25");
  await dialog.getByLabel("Disk space").press("Tab");
  await expect.poll(() => lastSettings(page)).toEqual({
    useTorrents: "off", uploadLimitKb: null, diskLimitGb: 25,
  });
  await dialog.getByRole("button", { name: "Clear all" }).click();
  await dialog.getByRole("button", { name: "Done" }).click();

  await control(page, "Filters").click();
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("off");
  await expect(dialog.getByLabel("Upload limit")).toHaveValue("");
  await expect(dialog.getByLabel("Disk space")).toHaveValue("25");
  await dialog.getByRole("button", { name: "Clear torrent data" }).click();
  await expect(dialog.getByRole("button", { name: "Torrent data cleared" })).toBeVisible();
  expect((await sent(page, "clearTorrentData")).length).toBe(1);
  await dialog.getByLabel("Use torrents").selectOption("On");
  await expect(dialog.getByText("others can see your IP address")).toBeVisible();
  await accessible(page);
});

test("wrong torrent limits are explained and not sent", async ({ page }) => {
  await open(page, "detail");
  await control(page, "Filters").click();
  const dialog = settings(page);
  for (const wrong of ["0", "501", "", "much"]) {
    await dialog.getByLabel("Disk space").fill(wrong);
    await expect(dialog.getByLabel("Disk space")).toHaveAccessibleDescription(
      "Type a number from 1 to 500.");
  }
  for (const wrong of ["63", "100001", "1.5"]) {
    await dialog.getByLabel("Upload limit").fill(wrong);
    await expect(dialog.getByLabel("Upload limit")).toHaveAccessibleDescription(
      "Type a number from 64 to 100000, or nothing.");
  }
  await dialog.getByRole("button", { name: "Done" }).click();
  expect(await sent(page, "updateSettings")).toEqual([]);
});

test("a torrent limit applies once it is typed, and not halfway", async ({ page }) => {
  await open(page, "detail");
  await control(page, "Filters").click();
  const upload = settings(page).getByLabel("Upload limit");
  // Taking the old number away is not a wish for no limit.
  await upload.fill("");
  await page.waitForTimeout(600);
  await upload.fill("5");
  await page.waitForTimeout(600);
  expect(await sent(page, "updateSettings")).toEqual([]);
  await upload.fill("500");
  await upload.press("Enter");
  await expect.poll(async () => (await lastSettings(page))?.uploadLimitKb).toBe(500);
  await settings(page).getByLabel("Disk space").fill("20");
  await settings(page).getByLabel("Use torrents").focus();
  await expect.poll(async () => (await lastSettings(page))?.diskLimitGb).toBe(20);
});

test("the notice is still there after a reload", async ({ page }) => {
  await open(page, "player-asked");
  await expect(notice(page)).toBeVisible();
  await page.reload();
  await expect(notice(page)).toBeVisible();
  await notice(page).getByRole("button", { name: "Cancel" }).click();
  await expect(notice(page)).toHaveCount(0);
});

test("the notice and the settings fit every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "player-asked");
    await expect(notice(page)).toBeVisible();
    for (const name of ["Use torrents", "Keep torrents off", "Cancel"]) {
      await expect(notice(page).getByRole("button", { name })).toBeInViewport({ ratio: 1 });
    }
    await fits(page);
    await open(page, "torrents-off");
    await control(page, "Filters").click();
    await settings(page).getByLabel("Disk space").scrollIntoViewIfNeeded();
    await fits(page);
    await open(page, "player-torrent");
    await control(page, "Sources").click();
    await fits(page);
  }
});
