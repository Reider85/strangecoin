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

function assertFocusInvariants(page: ParentNode): void {
  const skip = page.querySelector('.skip-link');
  expect(skip?.textContent?.trim().length, 'skip link must have a name').toBeGreaterThan(0);
  const main = page.querySelector('main#main');
  expect(main?.getAttribute('tabindex'), 'main must be programmatically focusable').toBe('-1');
  const controls = Array.from(page.querySelectorAll('button, a[href], input, select, textarea, [tabindex]'));
  expect(controls.length).toBeGreaterThan(0);
  for (const control of controls) {
    const tab = control.getAttribute('tabindex');
    expect(tab === null || !/^[1-9]/.test(tab), 'positive tabindex breaks DOM focus order').toBe(true);
    const labelText = (control as HTMLInputElement).labels?.[0]?.textContent?.trim();
    const name = control.getAttribute('aria-label') ?? control.getAttribute('title') ?? labelText ?? control.textContent?.trim();
    expect(name, `${control.tagName} needs an accessible name`).toBeTruthy();
  }
}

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
      assertFocusInvariants(document.body);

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
