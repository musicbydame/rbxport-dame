/**
 * The Auto Cues panel against the mock backend: "Preview in Deck" opens deck A
 * in preview for that track only, and the next track loaded opens normally.
 */
import { expect, test } from "@playwright/test";

test("Auto Cues respects the skip setting on first open and forced rescans", async ({ page }) => {
  // Both tracks in this fixture already have hot cues.
  await page.goto("/?tracks=2");
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)", { timeout: 20_000 });
  await page.getByTestId("topbar-auto-cues").click();
  const dialog = page.getByTestId("auto-cues-dialog");
  const skip = dialog.getByLabel("Skip tracks with existing hot cues");
  const scan = dialog.getByTestId("rescan-all-auto-cues");
  await expect(skip).toBeChecked();
  await expect(dialog).toContainText("All tracks already have hot cues");
  await skip.uncheck();
  await scan.click();
  await expect(dialog.getByRole("button", { name: "Preview in Deck" })).toHaveCount(2);
  await skip.check();
  await scan.click();
  await expect(dialog).toContainText("All tracks already have hot cues");
  await expect(dialog.getByTestId("apply-all-auto-cues")).toBeDisabled();
});

test("Preview in Deck previews that track once, not every track after it", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByTestId("browser-title")).toContainText("Tracks)");

  await page.getByTestId("topbar-auto-cues").click();
  const dialog = page.getByTestId("auto-cues-dialog");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Preview in Deck" }).first().click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("auto-cues-preview-banner")).toBeVisible();

  // A different browser track replaces it: no preview carried over.
  await page.locator('[role="gridcell"][data-col="title"]').nth(5).dblclick();
  await expect(page.getByTestId("auto-cues-preview-banner")).toBeHidden();
});
