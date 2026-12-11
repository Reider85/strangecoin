import { expect, test } from '@playwright/test';
import { installRecordedRoutes, isRecorded } from './recorded';

test.beforeEach(async ({ page }) => {
  if (isRecorded()) await installRecordedRoutes(page);
});

test('overview renders the real health response without fabricated fields', async ({ page }) => {
  await page.goto('/#/');
  await expect(page.locator('main#main')).toBeVisible();
  await expect(page.locator('h1')).toContainText('Network overview');
  await expect(page.locator('dd[data-testid="field-Chain ID"]')).toHaveText('3');
  await expect(page.locator('dd[data-testid="field-Tip"]')).not.toBeEmpty();
  await expect(page.locator('[data-testid="loading"], [data-testid="skeleton"]')).toHaveCount(0);
  await expect(page.locator('dd[data-testid="field-Difficulty"] [data-unavailable="true"]')).toHaveCount(1);
});
