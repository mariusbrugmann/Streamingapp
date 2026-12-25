import { expect, test, type Page } from "@playwright/test";
import { SIZES, accessible, fits, open, sent } from "./help.ts";

const LIST = "Listed by Test Library";
const entries = (page: Page) => page.getByRole("list", { name: LIST }).locator("> li");
const dialog = (page: Page) => page.getByRole("dialog");

async function openList(page: Page) {
  await open(page, "addon-lists");
  await page.getByRole("link", { name: "Addons it lists: Everyone’s" }).click();
}

test("an addon's own list opens from its card, and Back returns there", async ({ page }) => {
  await open(page, "addon-lists");
  const link = page.getByRole("link", { name: "Addons it lists: Everyone’s" });
  await link.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1, name: LIST })).toBeVisible();
  await expect(page.getByText("This list comes from Test Library, not from this app.")).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "Loading" })).toBeVisible();
  await expect(entries(page)).toHaveCount(3);
  await expect(entries(page).first()).toContainText("https://harbour.example/…/manifest.json");
  await accessible(page);
  await page.getByRole("button", { name: "Back" }).click();
  await expect(link).toBeFocused();
});

test("an entry installs only after its own dialog", async ({ page }) => {
  await openList(page);
  await page.getByRole("button", { name: "Install Harbour" }).click();
  await expect(dialog(page).getByRole("heading", { name: "Harbour Addon" })).toBeVisible();
  await expect(dialog(page).getByRole("textbox")).toHaveCount(0);
  await accessible(page);
  expect((await sent(page, "inspectAddon")).map(({ target }) => target.type)).toEqual(["listed"]);
  expect(await sent(page, "installAddon")).toEqual([]);
  await dialog(page).getByRole("button", { name: "Install", exact: true }).click();
  await expect(dialog(page)).toContainText("Harbour Addon is installed.");
  await dialog(page).getByRole("button", { name: "Done" }).click();
  await expect(entries(page).first()).toContainText("Installed");
  await expect(page.getByRole("button", { name: "Install Harbour" })).toHaveCount(0);
});

test("one that is installed already says so", async ({ page }) => {
  await openList(page);
  await expect(entries(page).filter({ hasText: "Quick Links" })).toContainText("Installed");
});

test("one that does not answer can be tried again or left", async ({ page }) => {
  await openList(page);
  await page.getByRole("button", { name: "Install Sunken" }).click();
  await expect(dialog(page).getByRole("alert")).toHaveText("The addon could not be reached.");
  await dialog(page).getByRole("button", { name: "Try again" }).click();
  await expect(dialog(page).getByRole("alert")).toBeVisible();
  await dialog(page).getByRole("button", { name: "Close" }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Install Sunken" })).toBeFocused();
});

test("an empty list and one that fails say so", async ({ page }) => {
  await open(page, "addon-lists");
  await page.getByRole("link", { name: "Addons it lists: Empty" }).click();
  await expect(page.getByText("The list is empty.")).toBeVisible();
  await page.getByRole("button", { name: "Back" }).click();
  await page.getByRole("link", { name: "Addons it lists: Broken" }).click();
  await expect(page.getByText("The addon replied with error 500.")).toBeVisible();
  await accessible(page);
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(entries(page)).toHaveCount(3);
});

test("nothing else in the app mentions lists of addons", async ({ page }) => {
  for (const route of ["/", "/discover"]) {
    await open(page, "addon-lists", route);
    await expect(page.getByRole("main").getByRole("heading").first()).toBeVisible();
    await expect(page.getByText(/it lists|listed by/i)).toHaveCount(0);
  }
  await open(page, "addons-none");
  await expect(page.getByText("Nothing is installed yet")).toBeVisible();
  await expect(page.getByText(/it lists|listed by/i)).toHaveCount(0);
});

for (const size of SIZES) {
  test(`the list fits ${size.width}×${size.height}`, async ({ page }) => {
    await page.setViewportSize(size);
    await openList(page);
    await expect(entries(page)).toHaveCount(3);
    await fits(page);
  });
}
