import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, control, fits, hasVisibleFocus, open, sent, shows } from "./help.ts";

const NOTICE = "To see which torrents work, the app tests several of them as soon as you open a "
  + "title, even before you press Play. It connects to other people, who can see your IP address. "
  + "During such a test and while you watch, parts of the video are also uploaded to them. Some networks and countries "
  + "restrict this. You are responsible for what you play.";

const notice = (page: Page) => page.getByRole("dialog", { name: "Torrents work differently" });
const sources = (page: Page) => page.getByRole("list", { name: "Sources", exact: true });
const playButton = (page: Page, name: string) =>
  sources(page).getByRole("listitem").filter({ hasText: name }).first()
    .getByRole("button", { name: /^Play / });
const pick = (page: Page, name: string) =>
  playButton(page, name).click();
const answers = async (page: Page) => (await sent(page, "answerTorrentNotice")).map((c) => c.accept);

test("the notice says when others see you", async ({ page }) => {
  await open(page, "detail");
  await expect(page.getByText("6 found")).toBeVisible();
  await playButton(page, "48 seeders").press("Enter");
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
  await expect(control(page, /^Play/)).toBeVisible();
  // This stage is short. Speeds change every second, so only the first people are announced.
  const said = await page.evaluateHandle(() => {
    const all = new Set<string>();
    new MutationObserver(() => {
      if (document.body.textContent!.includes("3 peers, 1.2 MB/s")) all.add("shown");
      for (const one of document.querySelectorAll('[role="status"]')) all.add(one.textContent!);
    }).observe(document.body, { subtree: true, childList: true, characterData: true });
    return all;
  });
  await control(page, /^Play/).click();
  await expect.poll(() => said.evaluate((all) => [...all])).toEqual(
    expect.arrayContaining(["shown", expect.stringMatching(/Opening the video.*Peers found/)]));
  expect((await said.evaluate((all) => [...all])).join()).not.toContain("MB/s");
});

test("activity is shown with the sources", async ({ page }) => {
  await open(page, "player-torrent");
  await control(page, "Sources").click();
  await expect(page.getByText("3 peers, 1.2 MB/s down, 40 kB/s up")).toBeVisible();
  await accessible(page);
});

const settings = (page: Page) => page.getByRole("region", { name: "Torrents" });
const lastSettings = async (page: Page) =>
  (await sent(page, "updateSettings")).at(-1)?.settings.torrents;

test("torrents can be set up in the settings", async ({ page }) => {
  await open(page, "settings");
  const dialog = settings(page);
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("ask");
  await dialog.getByLabel("Use torrents").selectOption("Off");
  await dialog.getByLabel("Upload limit").fill("");
  await dialog.getByLabel("Most disk space").fill("25");
  await dialog.getByLabel("Most disk space").press("Tab");
  await expect.poll(() => lastSettings(page)).toEqual({
    useTorrents: "off", uploadLimitKb: null, diskLimitGb: 25,
  });

  await page.evaluate(() => void (location.hash = "/title/movie/m1"));
  await expect(control(page, "Show 1 hidden")).toBeVisible();
  await page.goBack();
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("off");
  await expect(dialog.getByLabel("Upload limit")).toHaveValue("");
  await expect(dialog.getByLabel("Most disk space")).toHaveValue("25");
  await expect(dialog.getByText("deleted when you stop watching")).toBeVisible();

  // Nobody turns them on without having seen what they do.
  await dialog.getByLabel("Use torrents").selectOption("On");
  await expect(notice(page).getByText(NOTICE)).toBeVisible();
  await notice(page).getByRole("button", { name: "Cancel" }).click();
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("off");
  expect(await answers(page)).toEqual([]);
  await dialog.getByLabel("Use torrents").selectOption("On");
  await notice(page).getByRole("button", { name: "Use torrents" }).click();
  await expect(dialog.getByLabel("Use torrents")).toHaveValue("on");
  expect(await answers(page)).toEqual([true]);
  await accessible(page);
});

test("wrong torrent limits are explained and not sent", async ({ page }) => {
  await open(page, "settings");
  const dialog = settings(page);
  for (const wrong of ["0", "501", "", "much"]) {
    await dialog.getByLabel("Most disk space").fill(wrong);
    await expect(dialog.getByLabel("Most disk space")).toHaveAccessibleDescription(
      "Type a number from 1 to 500.");
  }
  for (const wrong of ["63", "100001", "1.5"]) {
    await dialog.getByLabel("Upload limit").fill(wrong);
    await expect(dialog.getByLabel("Upload limit")).toHaveAccessibleDescription(
      "Type a number from 64 to 100000, or nothing.");
  }
  await page.evaluate(() => void (location.hash = "/"));
  await expect(dialog).toHaveCount(0);
  expect(await sent(page, "updateSettings")).toEqual([]);
});

test("a torrent limit applies once it is typed, and not halfway", async ({ page }) => {
  await open(page, "settings");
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
  await settings(page).getByLabel("Most disk space").fill("20");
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
    await open(page, "settings");
    await settings(page).getByLabel("Most disk space").scrollIntoViewIfNeeded();
    await fits(page);
    await open(page, "player-torrent");
    await control(page, "Sources").click();
    await fits(page);
  }
});

test("tests a source by hand", async ({ page }) => {
  await open(page, "sources-torrents");
  const torrent = sources(page).getByRole("listitem").filter({ hasText: "120 seeders" });
  const button = torrent.getByRole("button", { name: /^Test / });
  await expect(torrent.getByText("Not tested")).toBeVisible();
  await expect(button).toBeHidden();
  await torrent.getByRole("button", { name: /120 seeders/ }).press("Enter");
  await button.press("Enter");
  await control(page, "Use torrents").click();
  await expect(torrent.getByText("Testing")).toBeVisible();
  await expect(torrent.getByText("Fast, 8 people have it")).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: /: Fast, 8 people have it$/ }))
    .toBeAttached();
  // Asked only once, and nothing starts to play.
  await button.press("Enter");
  await expect(button).toHaveAttribute("aria-disabled", "true");
  await expect(button).toBeFocused();
  await hasVisibleFocus(page);
  expect(await sent(page, "testSource")).toHaveLength(2);
  expect(await sent(page, "playStream")).toEqual([]);
  expect(await answers(page)).toEqual([true]);
  await accessible(page);
});

const torrents = (page: Page) => page.getByRole("region", { name: "Torrents" });

test("sets up and tests a proxy", async ({ page }) => {
  await open(page, "settings");
  await expect(torrents(page).getByText("Torrents use your own connection.")).toBeVisible();
  await control(page, "Set up a proxy").press("Enter");
  const dialog = page.getByRole("dialog", { name: "Proxy for torrents" });
  await expect(dialog.getByLabel("Address")).toBeFocused();
  await dialog.getByLabel("Address").fill("socks5://proxy.example");
  await dialog.getByLabel("Port").fill("70000");
  await expect(dialog.getByText("Type a number from 1 to 65535.")).toBeVisible();
  await dialog.getByLabel("Port").fill("1081");
  await dialog.getByLabel("Name").fill("me");
  await dialog.getByLabel("Password").fill("word");
  await accessible(page);
  await control(page, "Save and test").click();
  await expect(dialog.getByRole("alert")).toContainText("without a port");
  await dialog.getByLabel("Address").fill("proxy.example");
  await dialog.getByLabel("Address").press("Enter");
  await expect(dialog).toHaveCount(0);
  const through = "Torrents go through proxy.example, port 1081.";
  await expect(torrents(page).getByRole("status")).toHaveText(`${through} It works.`);
  const [, saved] = await sent(page, "setTorrentProxy");
  expect(saved).toMatchObject({ host: "proxy.example", port: 1081, user: "me", password: "word" });

  await control(page, "Change the proxy").click();
  await expect(dialog.getByLabel("Password")).toHaveValue("");
  await expect(dialog.getByLabel("Password")).toHaveAttribute("placeholder", "Keep the saved one");
  await page.keyboard.press("Escape");
  await control(page, "Test the proxy").press("Enter");
  await expect(torrents(page).getByRole("status")).toHaveText(`${through} Testing`);
  await expect(control(page, "Test the proxy")).toBeFocused();
  await expect(torrents(page).getByRole("status")).toHaveText(`${through} It works.`);
  await control(page, "Remove the proxy").click();
  await expect(torrents(page).getByRole("status")).toHaveText("Torrents use your own connection.");
});

test("a failing proxy says that torrents wait", async ({ page }) => {
  await open(page, "torrents-proxy-fails");
  await expect(torrents(page).getByRole("status")).toContainText("Torrents wait until it works");
  await accessible(page);
  await open(page, "torrents-proxy-unreadable");
  await expect(torrents(page).getByRole("status")).toContainText("could not be read");
  await expect(control(page, "Set up a proxy")).toBeVisible();
  await expect(control(page, "Remove the proxy")).toBeVisible();
  await expect(control(page, "Test the proxy")).toHaveCount(0);
});

test("the proxy fits every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "torrents-proxy");
    await expect(torrents(page).getByText("The app is connected for torrents.")).toBeVisible();
    await fits(page);
    await control(page, "Change the proxy").click();
    await fits(page);
  }
});
