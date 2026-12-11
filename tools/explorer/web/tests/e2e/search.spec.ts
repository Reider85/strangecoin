import { expect, test } from '@playwright/test';
import { installRecordedRoutes, isRecorded } from './recorded';

test.beforeEach(async ({ page }) => {
  if (isRecorded()) await installRecordedRoutes(page);
});

test('header search navigates to a real block hit', async ({ page }) => {
  const query = isRecorded() ? '50' : '1';
  await page.goto('/#/');
  await page.locator('#explorer-search').fill(query);
  await page.locator('form[role="search"] button').first().click();
  await expect(page.locator('.search-hit .badge-hit')).toContainText('Block');
  await expect(page.locator('.search-hit a')).toHaveAttribute('href', /\/block\//);
});
