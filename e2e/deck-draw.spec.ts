import { expect, test } from "@playwright/test";

test("loading an unanalysed song starts no scans, and Preview still works", async ({ page }) => {
  await page.goto("/?writable=1");
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)", { timeout: 20_000 });
  await page.evaluate(async () => {
    const moduleUrl = "/src/ipc/client.ts";
    const { getBackend } = await import(moduleUrl) as typeof import("../src/ipc/client");
    const backend = await getBackend();
    const scans: string[] = [];
    Object.assign(window, { scans });
    const analyse = backend.analyseTrack.bind(backend);
    const preview = backend.getTrackAutoCues!.bind(backend);
    backend.analyseTrack = (...args) => { scans.push("analysis"); return analyse(...args); };
    backend.getTrackAutoCues = id => { scans.push("preview"); return preview(id); };
  });
  const rows = page.getByRole("row");
  const index = await rows.evaluateAll(all => all.findIndex(row => row.querySelector('[data-col="bpm"]')?.textContent === ""));
  expect(index).toBeGreaterThanOrEqual(0);
  const row = rows.nth(index);
  const title = row.locator('[data-col="title"]');
  const name = await title.innerText();
  await title.dblclick();
  await expect(page.getByTestId("player-title")).toHaveText(name);
  const scans = () => page.evaluate(() => (window as unknown as { scans: string[] }).scans);
  expect(await scans()).toEqual([]);
  await page.getByTestId("preview-auto-cues-button").click();
  await expect(page.getByTestId("auto-cues-preview-banner")).toBeVisible();
  expect(await scans()).toEqual(["preview"]);
});
