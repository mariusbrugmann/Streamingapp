import { expect, test } from "@playwright/test";
import { accessible, open } from "./help.ts";

test("the licences of everything inside open by keyboard", async ({ page }) => {
  await open(page, "settings");
  await page.getByRole("link", { name: /^Licences/ }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Licences" })).toBeVisible();
  await expect(page.locator("details")).toHaveCount(3);
  const text = page.getByRole("region", { name: "Licence of Birch" });
  await expect(text).toHaveCount(0);
  await page.locator("summary", { hasText: "Birch 2.0" }).focus();
  await page.keyboard.press("Enter");
  await expect(text).toContainText("Copyright the authors of Birch");
  await page.keyboard.press("Tab");
  await expect(text).toBeFocused();
  await accessible(page);
});

test("without the file, it says where they are", async ({ page }) => {
  await open(page, "notices-missing");
  await expect(page.getByRole("alert")).toContainText(
    "The licences could not be read. They are also on the project's page.");
  await expect(page.getByRole("link", { name: "Back to the settings" })).toBeVisible();
});
