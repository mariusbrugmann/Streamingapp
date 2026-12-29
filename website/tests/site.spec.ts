import { existsSync } from "node:fs";
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

type Film = { seek: (t: number) => void; playing: boolean };

/** Opens the page, and waits for the film. */
async function open(page: Page) {
  await page.goto("/");
  await expect(page.locator("#film-button")).toBeVisible();
}
const app = (page: Page) => page.frameLocator("#app");
const band = (page: Page) =>
  page.evaluate(() => document.documentElement.style.getPropertyValue("--band"));

async function accessible(page: Page) {
  // The app has its own tests for this, and the film is not for screen readers.
  const { violations } = await new AxeBuilder({ page }).exclude(".film").exclude("#app").analyze();
  expect(violations.map(({ id, nodes }) => `${id}: ${nodes.map((n) => n.target).join(", ")}`)).toEqual([]);
}

test("loads without faults, without other sites, and stays at its top", async ({ page, baseURL }) => {
  const faults: string[] = [];
  page.on("pageerror", (error) => faults.push(error.message));
  page.on("console", (message) => message.type() === "error" && faults.push(message.text()));
  page.on("response", (answer) => answer.status() >= 400 && faults.push(answer.url()));
  page.on("request", (request) => {
    if (!request.url().startsWith(baseURL!) && !request.url().startsWith("data:")) faults.push(request.url());
  });
  await open(page);
  await expect(app(page).getByText("Nothing is installed yet")).toBeAttached();
  await page.waitForTimeout(1500);
  expect(faults).toEqual([]);
  expect(await page.evaluate(() => scrollY)).toBe(0);
});

for (const colorScheme of ["dark", "light"] as const) {
  test(`is accessible in ${colorScheme}, in every colour it offers`, async ({ page }) => {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await open(page);
    for (const summary of await page.locator("summary").all()) await summary.click();
    for (const colour of await page.getByRole("radio").all()) {
      await colour.check();
      await accessible(page);
    }
  });
}

test("fits every width", async ({ page }) => {
  await open(page);
  for (const width of [360, 414, 600, 832, 1024, 1440, 1920, 2560]) {
    await page.setViewportSize({ width, height: 800 });
    const over = await page.evaluate(() => {
      const wide = document.documentElement.clientWidth;
      // Those that reach outside are cut off there on purpose.
      return [...document.querySelectorAll("main *, .opening nav *, .offer *, footer *")]
        .filter((one) => !one.closest(".picture, .screen, pre, .hidden"))
        .filter((one) => one.getBoundingClientRect().right > wide + 1)
        .map((one) => `${one.tagName} ${one.textContent?.slice(0, 30)}`);
    });
    expect(over, `${width} pixels`).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
  }
});

test("a colour changes the page, the app and the film, also with the keyboard", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await open(page);
  const before = await band(page);
  await page.getByRole("radio", { name: "Teal" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "Blue" })).toBeChecked();
  const after = await band(page);
  expect(after).not.toBe(before);
  await expect.poll(() => page.frame({ url: /\/app\// })!.evaluate(() =>
    document.documentElement.style.getPropertyValue("--band"))).toBe(after);
  expect(await page.locator(".film-stage").evaluate((stage: HTMLElement) =>
    stage.style.getPropertyValue("--band"))).toBe(after);
  await page.getByRole("button", { name: "Light", exact: true }).press("Enter");
  await expect(page.locator("html")).toHaveCSS("color-scheme", "light");
  await expect(app(page).locator("html")).toHaveCSS("color-scheme", "light");
});

test("someone fills the empty app", async ({ page }) => {
  await open(page);
  await app(page).getByRole("button", { name: "Install an addon" }).click();
  await app(page).getByRole("textbox", { name: /addon’s link/ }).fill("https://films.example/manifest.json");
  await app(page).getByRole("button", { name: "Check", exact: true }).click();
  await app(page).getByRole("button", { name: "Install", exact: true }).click();
  await app(page).getByRole("button", { name: "Done" }).click();
  await app(page).getByRole("link", { name: "Home", exact: true }).click();
  await expect(app(page).getByRole("link", { name: /Paper Lanterns/ }).first()).toBeVisible();
});

test("the app goes on after a dead source", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "A film with a dead source" }).click();
  const play = app(page).getByRole("button", { name: "Play", exact: true });
  // It says so only for a moment, which a look now and then can miss.
  const body = await app(page).locator("body").elementHandle();
  await expect(play).toBeVisible();
  const seen = await body!.evaluateHandle((inside) => {
    const state = { done: false };
    new MutationObserver(() => {
      state.done ||= inside.textContent!.includes("Trying another source");
    }).observe(inside, { subtree: true, childList: true, characterData: true });
    return state;
  });
  await play.click();
  await expect.poll(() => seen.evaluate((state) => state.done)).toBe(true);
  await expect(app(page).getByRole("button", { name: "Pause" })).toBeAttached();
});

test("the simulation goes through every source and begins again", async ({ page }) => {
  await open(page);
  const fail = page.locator("#break");
  const states = () => page.locator("#chain li").evaluateAll((all) =>
    all.map((one) => (one as HTMLElement).dataset["state"]).join(" "));
  expect(await states()).toBe("playing waiting waiting waiting");
  for (const expected of ["failed playing waiting waiting", "failed failed playing waiting",
    "failed failed failed playing", "failed failed failed failed"]) {
    await fail.press("Enter");
    await expect.poll(states).toBe(expected);
  }
  await expect(page.locator("#chain-says")).toContainText("Every source has failed");
  await expect(fail).toHaveText("Start again");
  await fail.press("Enter");
  expect(await states()).toBe("playing waiting waiting waiting");
});

test("the film can be stopped, and waits for those who want no motion", async ({ page }) => {
  await open(page);
  const pointer = page.locator(".film-planes i").first();
  const moves = async () => {
    const before = await pointer.getAttribute("style");
    await page.waitForTimeout(300);
    return before !== await pointer.getAttribute("style");
  };
  expect(await moves()).toBe(true);
  await page.getByRole("button", { name: "Pause the film" }).click();
  expect(await moves()).toBe(false);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  expect(await moves()).toBe(false);
  await page.getByRole("button", { name: "Play the film" }).click();
  expect(await moves()).toBe(true);
});

/** Which share of the pixels clearly differs. */
const difference = (page: Page, one: Buffer, other: Buffer) => page.evaluate(async (pictures) => {
  const [a, b] = await Promise.all(pictures.map(async (picture) => {
    const image = new Image();
    image.src = `data:image/png;base64,${picture}`;
    await image.decode();
    const sheet = new OffscreenCanvas(image.width, image.height).getContext("2d")!;
    sheet.drawImage(image, 0, 0);
    return sheet.getImageData(0, 0, image.width, image.height).data;
  })) as [Uint8ClampedArray, Uint8ClampedArray];
  let count = 0;
  for (let n = 0; n < a.length; n += 4) {
    if ([0, 1, 2].some((part) => Math.abs(a[n + part]! - b[n + part]!) > 48)) count++;
  }
  return count / (a.length / 4);
}, [one, other].map((picture) => picture.toString("base64")));

test("a second of the film always looks the same", async ({ page }, info) => {
  await page.goto("/film.html?clean=1");
  await page.waitForFunction(() => "film" in window);
  const at = async (second: number) => {
    await page.evaluate((t) => (window as unknown as { film: Film }).film.seek(t), second);
    // Everything the film sets, in the stage and in its windows.
    const state = await page.evaluate(() => {
      const stage = document.querySelector(".film-stage")!;
      const windows = [...stage.querySelectorAll("iframe")].map((frame) => frame.contentDocument!);
      return [stage, ...windows.map((one) => one.documentElement)].flatMap((root) => [
        root.getAttribute("style"), root.textContent,
        // What is hidden may still stand where it was last.
        ...[...root.querySelectorAll("*")].map((one) => one.checkVisibility({ visibilityProperty: true })
          && `${one.getAttribute("style") ?? ""}|${one.scrollTop}|${one.scrollLeft}`),
        ...[...root.querySelectorAll("textarea")].map((one) => one.value),
        ...[...root.querySelectorAll<SVGSVGElement>(".film-picture svg")].map((one) => one.getCurrentTime()),
      ]);
    });
    await page.waitForTimeout(100);
    return { state, picture: await page.screenshot() };
  };
  const seconds = [5, 9, 13, 17.5, 21, 25];
  const first = [];
  for (const second of seconds) first.push(await at(second));
  for (const [n, second] of [...seconds.entries()].reverse()) {
    const again = await at(second);
    expect(again.state, `second ${second}`).toEqual(first[n]!.state);
    // The browser may draw the edges of letters a little differently the second time.
    const share = await difference(page, first[n]!.picture, again.picture);
    if (share) {
      info.annotations.push({ type: "difference", description: `second ${second}: ${share}` });
      await info.attach(`${second}-first`, { body: first[n]!.picture, contentType: "image/png" });
      await info.attach(`${second}-again`, { body: again.picture, contentType: "image/png" });
    }
    expect(share, `second ${second}`).toBeLessThan(0.001);
  }
});

test("its links lead somewhere", async ({ page }) => {
  await open(page);
  const links = await page.locator("a").evaluateAll((all) => all.map((a) => a.getAttribute("href")!));
  for (const link of links) {
    if (link.startsWith("#")) await expect(page.locator(link)).toBeAttached();
    const file = /\/blob\/main\/(.+)$/.exec(link)?.[1];
    if (file) expect(existsSync(new URL(`../../${file}`, import.meta.url)), file).toBe(true);
  }
});

test.describe("without scripts", () => {
  test.use({ javaScriptEnabled: false });
  test("everything can still be read", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await expect(page.locator(".film img")).toBeVisible();
    await expect(page.getByRole("heading", { name: "What it isn’t" }).last()).toBeVisible();
    await expect(page.locator(".opening")).toHaveCSS("background-color", "rgb(3, 131, 135)");
  });
});
