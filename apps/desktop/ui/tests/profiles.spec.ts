import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, hasVisibleFocus, open, posters, sent, shows,
} from "./help.ts";

const list = (page: Page) => page.getByRole("list", { name: "Profiles" });
const card = (page: Page, name: string) => list(page).locator("> li")
  .filter({ has: page.getByRole("heading", { name, exact: true }) });
const dialog = (page: Page) => page.getByRole("dialog");
const visit = (page: Page, path: string) =>
  page.evaluate((to) => void (location.hash = to), path);
const file = (content: object | string) => ({
  name: "Travel.profile.json", mimeType: "application/json",
  buffer: Buffer.from(typeof content === "string" ? content : JSON.stringify(content)),
});
const TRAVEL = {
  kind: "media-client-profile", version: 1, name: "Travel",
  addons: [
    { id: "one", name: "First Addon", link: "https://one.example/manifest.json" },
    { id: "two", name: "Second Addon" },
  ],
};
async function choose(page: Page, content: object | string) {
  await dialog(page).getByLabel("Profile file").setInputFiles(file(content));
}

test("the profiles say what they hold and which is in use", async ({ page }) => {
  await open(page, "profiles-many");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Profiles");
  await expect(card(page, "Default")).toContainText("3 addons");
  await expect(card(page, "Default")).toContainText("In use");
  await expect(card(page, "Kids")).toContainText("1 addon");
  await expect(card(page, "Kids")).not.toContainText("In use");
  await accessible(page);
});

test("the only profile cannot be deleted", async ({ page }) => {
  await open(page, "addons");
  await control(page, "Profiles").click();
  await expect(card(page, "Default")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Delete/ })).toHaveCount(0);
  // There is nothing to switch to.
  await expect(page.getByRole("banner").getByRole("button", { name: /^Profile/ })).toHaveCount(0);
});

test("a profile is made, renamed, copied and deleted by keyboard", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "New profile").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByLabel("Name")).toBeFocused();
  await page.keyboard.type("kids");
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByLabel("Name"))
    .toHaveAccessibleDescription("Another profile already has this name.");
  await accessible(page);
  await page.keyboard.press("Control+a");
  await page.keyboard.type("Guests");
  await page.keyboard.press("Enter");
  await expect(card(page, "Guests")).toContainText("In use");
  await expect(card(page, "Guests")).toContainText("No addons");
  await expect(page.getByRole("status").filter({ hasText: "Guests" }))
    .toHaveText("“Guests” is now in use.");

  await control(page, "Rename Guests").focus();
  await page.keyboard.press("Enter");
  // The old name is selected, so typing replaces it.
  await page.keyboard.type("Visitors");
  await page.keyboard.press("Enter");
  await expect(card(page, "Visitors")).toBeVisible();
  await expect(card(page, "Guests")).toHaveCount(0);
  await expect(control(page, "Rename Visitors")).toBeFocused();

  await control(page, "Duplicate Default").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByLabel("Name")).toHaveValue("Default copy");
  await page.keyboard.press("Enter");
  await expect(card(page, "Default copy")).toContainText("3 addons");
  await expect(card(page, "Default copy")).toContainText("In use");

  await control(page, "Use Kids").focus();
  await page.keyboard.press("Enter");
  await expect(card(page, "Kids")).toContainText("In use");
  await expect(card(page, "Kids")).toBeFocused();
  await hasVisibleFocus(page);

  await control(page, "Delete Default copy").focus();
  await page.keyboard.press("Enter");
  await expect(dialog(page).getByRole("button", { name: "Cancel" })).toBeFocused();
  await expect(dialog(page)).toContainText("Every addon in it is also in another profile.");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(card(page, "Default copy")).toHaveCount(0);
});

test("deleting names the addons whose links go too", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "Delete Default").click();
  await expect(dialog(page)).toContainText("Test Library, Slow Links");
  await expect(dialog(page)).not.toContainText("Quick Links");
  await expect(dialog(page)).toContainText("Another profile is used instead.");
  await accessible(page);
  await dialog(page).getByRole("button", { name: "Delete" }).click();
  await expect(card(page, "Default")).toHaveCount(0);
  await expect(list(page).getByText("In use")).toHaveCount(1);
});

test("exporting leaves the links out unless told otherwise", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "Export Kids").click();
  const links = dialog(page).getByLabel("Include addon links");
  await expect(links).not.toBeChecked();
  const warning = dialog(page)
    .getByText("Anyone with this file can use your addons, and any account in their links.");
  await expect(warning).toHaveCount(0);
  await links.check();
  await expect(warning).toBeVisible();
  await accessible(page);
  await links.uncheck();
  await dialog(page).getByRole("button", { name: "Export" }).click();
  await expect(dialog(page).getByRole("status"))
    .toHaveText("Saved as “Kids.profile.json” in your Downloads folder.");
  await dialog(page).getByRole("button", { name: "Done" }).click();
  await expect(control(page, "Export Kids")).toBeFocused();
  expect((await sent(page, "exportProfile")).map((c) => c.withLinks)).toEqual([false]);
});

test("importing shows what a file holds before it is saved", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "Import a profile").click();
  await accessible(page);
  await choose(page, { ...TRAVEL, name: "Kids" });
  await expect(dialog(page)).toContainText(/Ready to use.*First Addon/);
  await expect(dialog(page)).toContainText(/To add again.*Second Addon/);
  await expect(dialog(page).getByLabel("Name")).toHaveValue("Kids");
  await accessible(page);
  expect(await sent(page, "importProfile")).toEqual([]);
  await dialog(page).getByRole("button", { name: "Import" }).click();
  await expect(dialog(page).getByLabel("Name"))
    .toHaveAccessibleDescription("Another profile already has this name.");
  await dialog(page).getByLabel("Name").fill("Travel");
  await dialog(page).getByLabel("Name").press("Enter");
  await expect(card(page, "Travel")).toContainText("In use");
  await card(page, "Travel").getByRole("link", { name: "1 addon to add again" }).click();
  await expect(page.getByRole("list", { name: "To add again" })).toContainText("Second Addon");
});

test("a bad file is explained, and another can be chosen", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "Import a profile").click();
  await choose(page, "not a profile");
  await expect(dialog(page).getByRole("alert"))
    .toHaveText("This file is not a profile from this app.");
  await choose(page, TRAVEL);
  await expect(dialog(page).getByRole("alert")).toHaveCount(0);
  await expect(dialog(page).getByLabel("Name")).toHaveValue("Travel");
  // The same, now worse.
  await choose(page, "not a profile");
  await expect(dialog(page).getByLabel("Name", { exact: true })).toHaveCount(0);
  await expect(dialog(page).getByRole("button", { name: "Import" })).toHaveCount(0);

  await open(page, "import-bad");
  await control(page, "Import a profile").click();
  await choose(page, TRAVEL);
  await expect(dialog(page).getByRole("alert")).toContainText("newer version of the app");
});

test("a file that is too large is not read", async ({ page }) => {
  await open(page, "profiles-many");
  await control(page, "Import a profile").click();
  await choose(page, " ".repeat(10 * 1024 * 1024 + 1));
  await expect(dialog(page).getByRole("alert")).toHaveText("This file is too large to be a profile.");
  expect(await sent(page, "inspectImport")).toEqual([]);
});

test("addons without a link wait on the Addons page", async ({ page }) => {
  await open(page, "profiles-missing");
  const missing = page.getByRole("list", { name: "To add again" });
  await expect(missing.getByRole("listitem")).toHaveCount(2);
  await accessible(page);
  await control(page, "Add Lost Addon").click();
  await expect(page.getByRole("dialog", { name: "Install an addon" })).toBeVisible();
  await page.keyboard.press("Escape");
  await control(page, "Dismiss Lost Addon").click();
  await expect(missing.getByRole("listitem")).toHaveCount(1);
  await expect(control(page, "Dismiss Other Addon")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(missing).toHaveCount(0);
  expect((await sent(page, "forgetMissing")).map((c) => c.addonId)).toEqual(["lost", "other"]);
  await shows(page, { text: "Nothing is installed yet", action: "Install an addon" });
});

const switcher = (page: Page) =>
  page.getByRole("banner").getByRole("button", { name: /^Profile/ });

test("the top bar switches, and Home follows", async ({ page }) => {
  await open(page, "profiles-many", "/");
  await expect(posters(page).first()).toBeVisible();
  // Some lists of the old profile are still on their way.
  await switcher(page).focus();
  await page.keyboard.press("Enter");
  await accessible(page);
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitemradio", { name: "Kids" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(switcher(page)).toHaveAccessibleName("Profile Kids");
  await expect(switcher(page)).toBeFocused();
  await shows(page, { text: "Nothing to browse yet" });
  await page.waitForTimeout(1300);
  await expect(posters(page)).toHaveCount(0);

  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Default" }).click();
  await expect(posters(page).first()).toBeVisible();
});

test("a title asks the addons of the new profile", async ({ page }) => {
  await open(page, "profiles-many", "/title/movie/m1");
  await expect(page.getByRole("list", { name: "Sources", exact: true })).toBeVisible();
  await expect.poll(async () => (await sent(page, "openStreamSession")).length).toBe(1);
  await switcher(page).click();
  await page.getByRole("menuitemradio", { name: "Kids" }).click();
  await expect.poll(async () => (await sent(page, "openStreamSession")).length).toBe(2);
  expect((await sent(page, "closeStreamSession")).length).toBe(1);
  // Its details too, because the first profile may not have had them.
  expect((await sent(page, "getMeta")).length).toBe(2);
  await visit(page, "/settings");
  await expect(page.getByRole("heading", { name: "Source filters for Kids" })).toBeVisible();
});

test("the top bar fits the smallest window in a wide font too", async ({ page }) => {
  await page.setViewportSize(SIZES[0]!);
  await open(page, "profiles-many");
  await expect(card(page, "Default")).toBeVisible();
  await page.evaluate(() => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('* { font-family: "DejaVu Sans", Verdana !important; }');
    document.adoptedStyleSheets = [sheet];
  });
  await fits(page);
});

test("the profiles fit every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "profiles-many");
    await expect(card(page, "Default")).toBeVisible();
    await fits(page);
    await switcher(page).click();
    await expect(page.getByRole("menuitemradio").last()).toBeInViewport({ ratio: 1 });
    await fits(page);
    await open(page, "profiles-missing");
    await expect(page.getByRole("list", { name: "To add again" })).toBeVisible();
    await fits(page);
  }
});
