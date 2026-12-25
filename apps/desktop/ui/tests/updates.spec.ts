import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, fits, open, sent } from "./help.ts";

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
  await page.keyboard.press("Escape");
  await expect(notes).toHaveCount(0);

  await button(page, "Later").click();
  await expect(bar(page)).toHaveCount(0);
  await expect(bar(page).getByRole("button")).toHaveCount(0);
  await expect(page.getByRole("main")).toBeFocused();
  expect(await sent(page, "dismissUpdate")).toHaveLength(1);
});

test("it waits while something is watched", async ({ page }) => {
  await open(page, "update", "/player");
  await expect(page.getByRole("main")).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  await visit(page, "/youtube/aaaaaaaaaaa/Trailer");
  await expect(page.locator("iframe")).toBeAttached();
  await expect(bar(page)).toHaveCount(0);
  await visit(page, "/library");
  await expect(button(page, "Update")).toBeVisible();
});

test("the download shows how far it is", async ({ page }) => {
  await open(page, "update");
  await button(page, "Update").click();
  await expect(bar(page)).toBeFocused();
  await expect(bar(page).getByRole("progressbar")).toHaveAttribute("value", "60");
  await expect(bar(page).getByRole("status"))
    .toHaveText("Downloading version 0.2.0. The app restarts when it is ready and nothing plays.");
  await accessible(page);
  await expect(bar(page).getByRole("status"))
    .toHaveText("Installing version 0.2.0. The app starts again by itself.");
});

test("a failed update can be tried again", async ({ page }) => {
  await open(page, "update-refused");
  await expect(button(page, "What’s new")).toHaveCount(0);
  await button(page, "Update").click();
  await expect(bar(page).getByRole("status"))
    .toHaveText("The update could not be verified, so it was not installed.");
  await button(page, "Try again").click();
  await expect(bar(page).getByRole("status")).toContainText("Installing version 0.2.0");
  expect(await sent(page, "installUpdate")).toHaveLength(2);
});

test("the settings say who is asked, and ask at once", async ({ page }) => {
  await open(page, "settings");
  const about = page.getByRole("region", { name: "About" });
  const look = about.getByRole("checkbox", { name: "Look for new versions" });
  await expect(look).toBeChecked();
  await expect(look).toHaveAccessibleDescription(
    "The app asks GitHub once a day, and at every start while a new version waits. "
    + "GitHub sees your IP address.");
  await about.getByRole("button", { name: "Check now" }).click();
  await expect(about.getByRole("status")).toHaveText("This is the newest version.");
  await look.uncheck();
  await expect.poll(async () => (await sent(page, "updateSettings")).at(-1)?.settings.lookForUpdates)
    .toBe(false);

  await open(page, "update", "/settings");
  await about.getByRole("button", { name: "Check now" }).click();
  await expect(about.getByRole("status")).toHaveText("Version 0.2.0 is available.");
});
