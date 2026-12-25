import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, fits, open, sent, type ScenarioName } from "./help.ts";

const bar = (page: Page) => page.getByRole("region", { name: "New version" });
const button = (page: Page, name: string) => bar(page).getByRole("button", { name });
const visit = (page: Page, path: string) => page.evaluate((to) => void (location.hash = to), path);

test("a new version is announced without interrupting", async ({ page }) => {
  await open(page, "update");
  await expect(bar(page).getByRole("status")).toHaveText("Version 0.2.0 is available");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(bar(page).locator(":focus")).toHaveCount(0);
  await accessible(page);
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await fits(page);
  }

  await button(page, "What’s new").click();
  const notes = page.getByRole("dialog", { name: "What’s new in version 0.2.0" });
  await expect(notes).toContainText("<b>Fixed</b>: subtitles stay after a jump.");
  await accessible(page);
  await notes.getByRole("button", { name: "Show on GitHub" }).click();
  expect((await sent(page, "openLink"))[0]?.target).toEqual({ type: "releasePage" });
  await page.keyboard.press("Escape");
  await expect(notes).toHaveCount(0);

  await button(page, "Later").click();
  await expect(bar(page)).toHaveCount(0);
  await expect(bar(page).getByRole("button")).toHaveCount(0);
  await expect(page.getByRole("main")).toBeFocused();
  expect(await sent(page, "dismissUpdate")).toHaveLength(1);
});

test("the bar never covers a film", async ({ page }) => {
  await open(page, "update", "/player");
  await expect(page.getByRole("main")).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  await visit(page, "/youtube/aaaaaaaaaaa/Trailer");
  await expect(page.locator("iframe")).toBeAttached();
  await expect(bar(page)).toHaveCount(0);
  await visit(page, "/library");
  await expect(button(page, "Download")).toBeVisible();
});

test("the download shows how far it is, and then waits", async ({ page }) => {
  await open(page, "update");
  await button(page, "Download").click();
  await expect(bar(page)).toBeFocused();
  await expect(bar(page).getByRole("progressbar")).toHaveAttribute("value", /^\d+$/);
  await expect(bar(page).getByRole("status")).toHaveText("Downloading version 0.2.0");
  await accessible(page);
  await expect(bar(page).getByRole("status")).toHaveText("Version 0.2.0 is ready to install");
  expect(await sent(page, "installUpdate")).toHaveLength(0);
  await button(page, "Restart and install").click();
  await expect(bar(page).getByRole("status"))
    .toHaveText("Installing version 0.2.0. The app starts again by itself.");
  await expect(bar(page).getByRole("button")).toHaveCount(0);
});

test("a failed update can be tried again", async ({ page }) => {
  await open(page, "update-refused");
  await expect(button(page, "Download")).toBeVisible();
  await expect(button(page, "What’s new")).toHaveCount(0);
  await button(page, "Download").click();
  await expect(bar(page).getByRole("status"))
    .toHaveText("The update could not be verified, so it was not installed.");
  await button(page, "Try again").click();
  await expect(bar(page).getByRole("status")).toContainText("ready to install");
  expect(await sent(page, "downloadUpdate")).toHaveLength(2);
});

// Settings

const section = (page: Page) => page.getByRole("region", { name: "Updates" });
const main = (page: Page, name: string) => section(page).getByRole("button", { name });
const says = (page: Page, text: string) =>
  expect(section(page).getByRole("status")).toHaveText(text);

const states: [ScenarioName, text: string, button: string | null, showsBar: boolean][] = [
  ["settings", "The app has not looked for a new version since it started.", "Check for updates", false],
  ["update-checking", "Looking for a new version", "Check for updates", false],
  ["update-up-to-date", "This is the newest version.", "Check for updates", false],
  ["update", "Version 0.2.0 is available.", "Download", true],
  ["update-downloading", "Downloading version 0.2.0", "Download", true],
  ["update-ready", "Version 0.2.0 is ready to install.", "Restart and install", true],
  ["update-offline",
    "The app could not ask for new versions. Check your internet connection.", "Try again", false],
  ["update-unsupported", "This copy of the app cannot update itself.", null, false],
];
for (const [name, text, action, showsBar] of states) {
  test(`${name}: the settings say so`, async ({ page }) => {
    await open(page, name, "/settings");
    await says(page, text);
    for (const part of ["This app", "Player", "Torrent engine"]) {
      await expect(section(page).getByText(part, { exact: true })).toBeVisible();
    }
    if (action) await expect(main(page, action)).toBeVisible();
    else await expect(section(page).getByRole("button")).toHaveCount(0);
    await expect(bar(page)).toHaveCount(showsBar ? 1 : 0);
    await accessible(page);
    for (const size of SIZES) {
      await page.setViewportSize(size);
      await fits(page);
    }
  });
}

test("one button leads from the check to the restart", async ({ page }) => {
  await open(page, "update-offline");
  await expect(section(page).getByText("Not yet")).toBeVisible();
  await main(page, "Try again").press("Enter");
  await says(page, "This is the newest version.");
  await expect(main(page, "Check for updates")).toBeFocused();
  await expect(section(page).getByText("Not yet")).toHaveCount(0);

  await open(page, "update", "/settings");
  await button(page, "Later").click();
  await expect(bar(page)).toHaveCount(0);
  await main(page, "Check for updates").press("Enter");
  await says(page, "Looking for a new version");
  await says(page, "Version 0.2.0 is available.");
  await expect(main(page, "Check for updates")).toBeFocused();
  await main(page, "Download").press("Enter");
  await expect(section(page).getByRole("progressbar")).toHaveAttribute("value", /^\d+$/);
  await expect(section(page).getByText(/^\d+%$/)).toBeVisible();
  // Another press does nothing.
  await page.keyboard.press("Enter");
  await says(page, "Version 0.2.0 is ready to install.");
  expect(await sent(page, "downloadUpdate")).toHaveLength(1);
  await expect(main(page, "Restart and install")).toBeFocused();
  await page.keyboard.press("Enter");
  await says(page, "Installing version 0.2.0. The app starts again by itself.");
});

test("the settings say who is asked, and stop asking", async ({ page }) => {
  await open(page, "settings");
  const look = section(page).getByRole("checkbox", { name: "Look for new versions" });
  await expect(look).toBeChecked();
  await expect(look).toHaveAccessibleDescription(
    "The app asks GitHub once a day, and at every start while a new version waits. "
    + "GitHub sees your IP address. Nothing is downloaded or installed until you say so.");
  await look.uncheck();
  await expect.poll(async () => (await sent(page, "updateSettings")).at(-1)?.settings.lookForUpdates)
    .toBe(false);
});
