import { expect, test, type Page } from "@playwright/test";
import {
  SIZES, accessible, control, fits, hasVisibleFocus, open, sent, shows, type ScenarioName, type Shown,
} from "./help.ts";

const states: Partial<Record<ScenarioName, Shown>> = {
  addons: { text: ["Test Library", "quick.example", "May use peer-to-peer sharing"], action: "Install an addon" },
  "addons-none": { text: "Nothing is installed yet", action: "Install an addon" },
  "addons-activity": { text: ["Diary", "can be told what you play"] },
  "addons-health": {
    text: ["It could not be reached.", "It now offers something else", "It needs its settings"],
    action: "Configure Undecided",
  },
};

for (const [name, shown] of Object.entries(states)) {
  test(`${name} shows its message and action`, async ({ page }) => {
    await open(page, name as ScenarioName);
    await shows(page, shown);
    await accessible(page);
  });
}

const dialog = (page: Page) => page.getByRole("dialog");
const cards = (page: Page) => page.getByRole("list", { name: "Installed" }).locator("> li");

async function check(page: Page, text: string) {
  await control(page, "Install an addon").click();
  await dialog(page).getByRole("textbox").fill(text);
  await dialog(page).getByRole("button", { name: "Check" }).click();
}

const problems: [string, string, string?][] = [
  ["bad address", "not an address", "That is not a valid address."],
  ["unreachable", "https://offline.example/manifest.json", "The addon could not be reached."],
  ["not a manifest", "https://website.example/manifest.json", "That is not an addon manifest"],
  ["bad JSON", "{oops", "That JSON could not be read"],
  ["no address", "{}", "This manifest does not say where the addon is"],
];
for (const [name, text, message] of problems) {
  test(`install says what is wrong: ${name}`, async ({ page }) => {
    await open(page, "addons");
    await check(page, text);
    await expect(dialog(page).getByText(message!)).toBeVisible();
    // The text stays, so that it can be corrected.
    await expect(dialog(page).getByRole("textbox")).toHaveValue(text);
    await accessible(page);
  });
}

test("the menu of the last addon opens in sight", async ({ page }) => {
  await page.setViewportSize({ width: 960, height: 600 });
  await open(page, "addons");
  await page.getByRole("button", { name: /^More for / }).last().click();
  await expect(page.getByRole("menuitem", { name: "Remove" })).toBeInViewport({ ratio: 1 });
});

test("install: paste, check, review, install", async ({ page }) => {
  await open(page, "addons-none");
  await check(page, "http://good.example/secret-key/manifest.json");
  const box = dialog(page);
  for (const text of ["Good Addon", "good.example", "2.0.1", "Lists of titles", "Not encrypted"]) {
    await expect(box.getByText(text).first()).toBeVisible();
  }
  await expect(box).not.toContainText("secret-key");
  await accessible(page);
  await expect(page.getByText("Nothing is installed yet")).toBeAttached();
  await box.getByRole("button", { name: "Install" }).click();
  await expect(box.getByText("Good Addon is installed.")).toBeVisible();
  await box.getByRole("button", { name: "Install another" }).click();
  await expect(box.getByRole("textbox")).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(cards(page)).toHaveCount(1);
});

test("an addon that needs its settings opens its page first", async ({ page }) => {
  await open(page, "addons");
  await check(page, "https://settings.example/manifest.json");
  await expect(dialog(page).getByText("has to be set up on its own page")).toBeVisible();
  await expect(dialog(page).getByRole("button", { name: "Install", exact: true })).toHaveCount(0);
  await dialog(page).getByRole("button", { name: "Open its page" }).click();
  await expect(dialog(page).getByRole("textbox")).toHaveValue("");
  await expect(dialog(page).getByText("Paste the link you get there")).toBeVisible();
});

test("an installed addon is pointed out", async ({ page }) => {
  await open(page, "addons");
  await check(page, "https://quick.example/other/manifest.json");
  await expect(dialog(page).getByText("already installed")).toBeVisible();
  await dialog(page).getByRole("button", { name: "Show it" }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(cards(page).filter({ hasText: "Quick Links" })).toBeFocused();
});

test("cancelling a check ignores its late answer", async ({ page }) => {
  await open(page, "addons");
  await check(page, "https://slow.example/manifest.json");
  await expect(dialog(page).getByText("Checking")).toBeVisible();
  await dialog(page).getByRole("button", { name: "Cancel" }).click();
  await dialog(page).getByRole("textbox").fill("https://fast.example/manifest.json");
  await dialog(page).getByRole("button", { name: "Check" }).click();
  await expect(dialog(page).getByText("Fast Addon")).toBeVisible();
  await page.waitForTimeout(3000);
  await expect(dialog(page).getByText("Fast Addon")).toBeVisible();
  await expect(dialog(page).getByText("Slow Addon")).toHaveCount(0);
});

test("removing asks first and says what is lost", async ({ page }) => {
  await open(page, "addons");
  await control(page, "More for Quick Links").click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await expect(dialog(page)).toContainText("its address and settings are deleted from this PC");
  await accessible(page);
  await dialog(page).getByRole("button", { name: "Keep it" }).click();
  await expect(cards(page)).toHaveCount(3);
  await control(page, "More for Quick Links").click();
  await page.getByRole("menuitem", { name: "Remove" }).click();
  await dialog(page).getByRole("button", { name: "Remove" }).click();
  await expect(cards(page)).toHaveCount(2);
  await expect(page.getByText("Quick Links")).toHaveCount(0);
  // The keyboard is not left on something that is gone.
  await expect(page.locator(":focus")).not.toHaveCount(0);
});

test("reorder with the keyboard", async ({ page }) => {
  await open(page, "addons");
  await control(page, "More for Slow Links").press("Enter");
  const up = page.getByRole("menuitem", { name: "Move up" });
  await expect(up).toBeFocused();
  await accessible(page);
  await page.keyboard.press("Enter");
  await expect(cards(page).nth(1)).toContainText("Slow Links");
  await expect(up).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(cards(page).first()).toContainText("Slow Links");
  await expect(up).toHaveAttribute("aria-disabled", "true");
  // Focus moves on to an item that still does something.
  await expect(page.getByRole("menuitem", { name: "Move down" })).toBeFocused();
  await hasVisibleFocus(page);
  await page.keyboard.press("Escape");
  await expect(control(page, "More for Slow Links")).toBeFocused();
});

test("switches change the addon", async ({ page }) => {
  await open(page, "addons");
  const slow = cards(page).filter({ hasText: "Slow Links" });
  await slow.getByLabel("In use").uncheck();
  await expect(slow.getByLabel("In use")).not.toBeChecked();
  await slow.getByLabel("Role").selectOption("Main");
  await slow.getByText("More settings").click();
  await expect(slow.getByLabel("Longest wait")).toHaveValue("3000");
  await slow.getByLabel("Longest wait").selectOption("4 seconds");
  await expect(slow.getByLabel("Longest wait")).toHaveValue("4000");
  await slow.getByLabel("Test links and torrents before Play").uncheck();
  await expect(slow.getByLabel("Test links and torrents before Play")).not.toBeChecked();
  const library = cards(page).filter({ hasText: "Test Library" });
  await expect(library.getByLabel("Ask first for details")).toBeChecked();
  await library.getByLabel("Ask first for details").uncheck();
  await expect(library.getByLabel("Ask first for details")).not.toBeChecked();
  // An addon without details is not offered for them.
  await expect(slow.getByLabel("Ask first for details")).toHaveCount(0);
});

test("a changed addon is accepted by its owner", async ({ page }) => {
  await open(page, "addons-health");
  const grown = cards(page).filter({ hasText: "Grown" });
  await grown.getByRole("button", { name: "Keep it" }).click();
  await expect(grown.getByText("It now offers something else")).toHaveCount(0);
});

test("the addon page fits every window", async ({ page }) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    await open(page, "addons");
    await expect(cards(page)).toHaveCount(3);
    await fits(page);
  }
});

test("sharing is explained before it is turned on", async ({ page }) => {
  await open(page, "addons-activity");
  const diary = cards(page).filter({ hasText: "Diary" });
  const play = diary.getByLabel("Share what I play");
  await expect(play).not.toBeChecked();
  for (const answer of ["Cancel", "Escape"]) {
    await play.click();
    await expect(dialog(page)).toContainText("diary.example");
    await expect(dialog(page)).toContainText("start, pause, seek and stop");
    await accessible(page);
    if (answer === "Escape") await page.keyboard.press("Escape");
    else await dialog(page).getByRole("button", { name: "Cancel" }).click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(play).not.toBeChecked();
    await expect(play).toBeFocused();
  }
  expect(await sent(page, "updateAddon")).toEqual([]);
  await play.press("Space");
  await dialog(page).getByRole("button", { name: "Share it" }).click();
  await expect(play).toBeChecked();
  const changes = diary.getByLabel("Share library changes");
  await changes.click();
  await expect(dialog(page)).toContainText("add to or remove from your library");
  await dialog(page).getByRole("button", { name: "Share it" }).click();
  await expect(changes).toBeChecked();
  expect((await sent(page, "updateAddon")).map((c) => c.patch))
    .toEqual([{ sharePlayback: true }, { shareLibrary: true }]);
  // Turning it off needs no explanation.
  await play.uncheck();
  await expect(play).not.toBeChecked();
  await expect(dialog(page)).toHaveCount(0);
});

test("sharing is absent for other addons", async ({ page }) => {
  await open(page, "addons-activity");
  await expect(cards(page)).toHaveCount(3);
  await expect(page.getByLabel("Share what I play")).toHaveCount(2);
  await expect(page.getByLabel("Share library changes")).toHaveCount(1);
});
