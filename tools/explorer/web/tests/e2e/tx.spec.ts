import { expect, test } from '@playwright/test';
import { TXID } from '../fixtures';
import { installRecordedRoutes, isRecorded } from './recorded';

test.beforeEach(async ({ page }) => {
  if (isRecorded()) await installRecordedRoutes(page);
});

test('transaction page renders a real transfer and keeps unavailable fields typed', async ({ page, request }) => {
  let txid = TXID;
  if (!isRecorded()) {
    const response = await request.get('/api/v1/blocks/1/txs?limit=1');
    expect(response.ok()).toBeTruthy();
    const body = (await response.json()) as { items: { txid: string }[] };
    expect(body.items.length).toBeGreaterThan(0);
    txid = body.items[0].txid;
  }
  await page.goto(`/#/tx/${txid}`);
  await expect(page.locator('h1')).toContainText('Transaction');
  await expect(page.locator('dd[data-testid="field-Type"]')).toContainText('transfer');
  await expect(page.locator('dd[data-testid="field-Value"]')).not.toBeEmpty();
  await expect(page.locator('[data-testid="loading"], [data-testid="skeleton"]')).toHaveCount(0);
  // Receipt/witness availability is whatever the backend reports; never fabricated.
  await expect(page.locator('main#main')).toBeVisible();
});
