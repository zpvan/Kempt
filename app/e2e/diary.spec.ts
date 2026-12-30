import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test, expect } from "@playwright/test";

function localToday(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
}

test("writes a diary and previews it in month and year views", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const today = localToday();

  await page.goto("/");
  await page.locator(".main-nav button", { hasText: "Diary" }).click();
  await expect(page.locator(".diary-layout")).toBeVisible();

  await page.locator(".diary-write-btn").click();
  await page.locator(".diary-textarea").fill("Shipped the diary feature\nReviewed pull requests");
  await page.locator(".diary-save-btn").click();

  await expect(page.locator(".diary-day-panel")).toContainText("Shipped the diary feature");
  await expect(page.locator(`.diary-calendar .diary-day-cell[data-date="${today}"]`)).toHaveClass(/has-entry/);

  const listResponse = await page.request.post("/api/rpc/diary.list", { data: { userId: "admin" } });
  expect(listResponse.ok()).toBeTruthy();
  const diaries = await listResponse.json();
  expect(diaries).toHaveLength(1);
  expect(diaries[0].date).toBe(today);

  await page.locator(".diary-mode-year").click();
  await expect(page.locator(".diary-year-view")).toBeVisible();
  await expect(page.locator(`button.diary-heat-cell[data-date="${today}"]`)).toHaveClass(/level-1/);
  const monthItem = page.locator(".diary-month-item", { hasText: "Shipped the diary feature" });
  await expect(monthItem).toBeVisible();

  await monthItem.click();
  await expect(page.locator(".diary-month-wrap")).toBeVisible();
  await expect(page.locator(".diary-day-panel")).toContainText("Reviewed pull requests");

  await page.reload();
  await page.locator(".main-nav button", { hasText: "Diary" }).click();
  await expect(page.locator(".diary-day-panel")).toContainText("Shipped the diary feature");
  expect(errors).toEqual([]);
});

test("exports diary JSON and imports with merge by date", async ({ page }) => {
  const today = localToday();
  const listRes = await page.request.post("/api/rpc/diary.list", { data: { userId: "admin" } });
  const existing = await listRes.json() as Array<{ date: string }>;
  for (const item of existing) {
    await page.request.post("/api/rpc/diary.delete", { data: { userId: "admin", date: item.date } });
  }

  await page.goto("/");
  await page.locator(".main-nav button", { hasText: "Diary" }).click();
  await page.locator(".diary-write-btn").click();
  await page.locator(".diary-textarea").fill("Original line");
  await page.locator(".diary-save-btn").click();
  await expect(page.locator(".diary-day-panel")).toContainText("Original line");

  const downloadPromise = page.waitForEvent("download");
  await page.locator(".diary-export-btn").click();
  const download = await downloadPromise;
  expect(download.suggestedFilename()).toMatch(/^kempt-diaries-\d{4}-\d{2}-\d{2}\.json$/);
  const downloadPath = await download.path();
  expect(downloadPath).not.toBeNull();
  const exported = JSON.parse(fs.readFileSync(downloadPath!, "utf-8"));
  expect(exported.format).toBe("kempt-diaries");
  expect(exported.version).toBe(1);
  expect(exported.entries).toHaveLength(1);
  expect(exported.entries[0].content).toBe("Original line");

  const importFile = path.join(os.tmpdir(), `kempt-diary-import-${process.pid}-${Date.now()}.json`);
  fs.writeFileSync(importFile, JSON.stringify({
    app: "Kempt",
    format: "kempt-diaries",
    version: 1,
    exportedAt: new Date().toISOString(),
    entries: [
      { date: today, content: "Original line\nImported extra line" },
      { date: "2020-05-06", content: "A past memory" },
    ],
  }), "utf-8");

  try {
    await page.locator(".diary-import-btn").click();
    await expect(page.locator(".diary-import-dialog")).toBeVisible();
    const chooserPromise = page.waitForEvent("filechooser");
    await page.locator(".diary-import-dialog .json-dropzone").click();
    const chooser = await chooserPromise;
    await chooser.setFiles(importFile);

    await expect(page.locator(".diary-import-preview")).toContainText("1 new");
    await expect(page.locator(".diary-import-preview")).toContainText("1 to merge");

    await page.locator(".diary-import-confirm").click();
    await expect(page.locator(".diary-import-dialog")).toHaveCount(0);

    const afterRes = await page.request.post("/api/rpc/diary.list", { data: { userId: "admin" } });
    const after = await afterRes.json() as Array<{ date: string; content: string }>;
    expect(after).toHaveLength(2);
    const todayEntry = after.find((item) => item.date === today);
    expect(todayEntry?.content).toBe("Original line\nImported extra line");

    await page.locator(".diary-import-btn").click();
    const chooserAgainPromise = page.waitForEvent("filechooser");
    await page.locator(".diary-import-dialog .json-dropzone").click();
    await (await chooserAgainPromise).setFiles(importFile);
    await page.locator(".diary-import-confirm").click();
    await expect(page.locator(".diary-import-dialog")).toHaveCount(0);

    const thirdRes = await page.request.post("/api/rpc/diary.list", { data: { userId: "admin" } });
    const third = await thirdRes.json() as Array<{ date: string; content: string }>;
    expect(third).toHaveLength(2);
    expect(third.find((item) => item.date === today)?.content).toBe("Original line\nImported extra line");
  } finally {
    fs.rmSync(importFile, { force: true });
  }
});
