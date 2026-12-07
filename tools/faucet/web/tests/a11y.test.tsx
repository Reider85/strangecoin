import { cleanup, render, waitFor } from '@solidjs/testing-library';
import axe from 'axe-core';
import { afterEach, describe, expect, it } from 'vitest';
import { AppProvider } from '../src/app-context';
import { App } from '../src/App';
import { failingApi, fixtureApi, config } from './fixtures';

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

describe('WCAG AA (axe-core 4.9.1, 0 critical)', () => {
  for (const [name, api] of [
    ['loaded', fixtureApi()],
    ['rate-limited', failingApi('rate_limited', 86400, 'ip')],
  ] as const) {
    it(`${name}: faucet page has no critical axe violations`, async () => {
      window.location.hash = '#/';
      render(() => (
        <AppProvider api={api} config={config}>
          <App />
        </AppProvider>
      ));

      await waitFor(() => expect(document.querySelector('main')?.textContent?.length).toBeGreaterThan(20));
      await new Promise((resolve) => setTimeout(resolve, 10));

      const results = await axe.run(document.body, {
        resultTypes: ['violations'],
        rules: {
          // jsdom has no layout engine; contrast is gated by gen_tokens.py --check.
          'color-contrast': { enabled: false },
        },
      });
      const critical = results.violations.filter((violation) => violation.impact === 'critical');
      expect(critical, JSON.stringify(critical.map((item) => ({ id: item.id, nodes: item.nodes.length })))).toEqual([]);
    });
  }
});
