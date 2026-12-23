import type { Page, Route } from '@playwright/test';
import {
  address,
  block,
  contract,
  detail,
  events,
  fees,
  health,
  searchResponse,
  tip,
  tx,
} from '../fixtures';

function json(route: Route, body: unknown): Promise<void> {
  return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
}

/**
 * Recorded S4-core-P05 response shapes (same module the jsdom smoke uses).
 * Fulfilled in-page so the browser exercise needs no node, no CORS and no
 * RocksDB; this is a browser smoke, not backend e2e (ADR-0036 Amendment C).
 */
export async function installRecordedRoutes(page: Page): Promise<void> {
  await page.route('**/health', (route) => json(route, health));
  await page.route('**/api/v1/**', (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (path === '/api/v1/blocks') {
      return json(route, { items: [block], next_cursor: null, limit: 20, truncated: false });
    }
    if (/^\/api\/v1\/blocks\/[^/]+\/txs$/.test(path)) {
      return json(route, { items: [tx], next_cursor: null, limit: 20, truncated: false });
    }
    if (path.startsWith('/api/v1/txs/')) return json(route, detail);
    if (path.startsWith('/api/v1/addresses/')) return json(route, address);
    if (path.startsWith('/api/v1/contracts/')) return json(route, contract);
    if (path === '/api/v1/events') return json(route, events);
    if (path === '/api/v1/fees') return json(route, fees);
    if (path === '/api/v1/search') return json(route, searchResponse(url.searchParams.get('q') ?? ''));
    // Unknown routes fail closed instead of masquerading as a valid response.
    return route.fulfill({
      status: 404,
      contentType: 'application/json',
      body: JSON.stringify({ error: { code: 'not_found', message: path } }),
    });
  });
  await page.route('**/sc_getTip', (route) => json(route, { result: tip }));
}

export function isRecorded(): boolean {
  return (process.env.STRANGECOIN_WEB_E2E_MODE ?? 'recorded') === 'recorded';
}
