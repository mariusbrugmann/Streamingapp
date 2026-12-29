import { expect, test } from "@playwright/test";
import { accessible } from "./help.ts";

// What the website shows inside its page.

type Page = { setAccent: (accent: string) => void; setDark: (on: boolean | null) => void };

test("the preview fills up once an addon is there, without the menu of the tests", async ({ page }) => {
  await page.goto("/?demo&scenario=demo-empty#/");
  await expect(page.locator("header select")).toHaveCount(0);
  await expect(page.locator(".poster")).toHaveCount(0);
  await page.goto("/?demo&scenario=demo-empty#/addons");
  await page.getByRole("button", { name: "Install an addon" }).click();
  await page.getByRole("textbox", { name: /addon’s link/ })
    .fill("https://films.example/manifest.json");
  await page.getByRole("button", { name: "Check", exact: true }).click();
  await page.getByRole("button", { name: "Install", exact: true }).click();
  await expect(page.getByText("Films Addon is installed.")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("link", { name: "Home", exact: true }).click();
  await expect(page.getByRole("link", { name: /Paper Lanterns/ }).first()).toBeVisible();
});

test("a dead source hands over to the next, and the picture moves behind the player", async ({ page }) => {
  await page.goto("/?demo&scenario=demo-title#/title/movie/m1");
  await page.getByRole("button", { name: /^Play/ }).first().click();
  await expect(page.locator("html.video")).toBeAttached();
  await expect(page.locator("html")).toHaveAttribute("style", /background/);
});

test("the page around it chooses the colours", async ({ page }) => {
  await page.goto("/?demo&scenario=demo#/");
  await page.waitForFunction(() => "setDark" in window);
  for (const dark of [true, false]) {
    await page.evaluate((on) => {
      const { setAccent, setDark } = window as unknown as Page;
      setAccent("#ca5010");
      setDark(on);
    }, dark);
    await expect(page.locator("html")).toHaveCSS("color-scheme", dark ? "dark" : "light");
    await accessible(page);
  }
});
