import { cleanup, render, waitFor } from '@solidjs/testing-library';
import axe from 'axe-core';
import { HashRouter, Route } from '@solidjs/router';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { ConsoleClient } from '../src/api/client';
import { ApiProvider } from '../src/api/context';
import { Layout } from '../src/components/Layout';
import { setLocale } from '../src/i18n';
import { AcpInspector } from '../src/pages/AcpInspector';
import { Activity } from '../src/pages/Activity';
import { Escrow } from '../src/pages/Escrow';
import { McpCatalog } from '../src/pages/McpCatalog';
import { Playground } from '../src/pages/Playground';
import type { ConsoleApi } from '../src/api/client';

class NoopSocket {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  send() {}
  close() {}
}

const api: ConsoleApi = new ConsoleClient({
  graphqlUrl: null,
  agentRpcUrl: null,
  explorerApiBaseUrl: null,
  mcpHttpUrl: null,
});

const pages = [
  { name: 'activity', hash: '#/', route: '/', component: Activity, marker: 'Activity feed' },
  { name: 'acp', hash: '#/acp', route: '/acp', component: AcpInspector, marker: 'ACP inspector' },
  { name: 'escrow', hash: '#/escrow', route: '/escrow', component: Escrow, marker: 'Escrow monitor' },
  { name: 'playground', hash: '#/playground', route: '/playground', component: Playground, marker: 'agent_* playground' },
  { name: 'mcp', hash: '#/mcp', route: '/mcp', component: McpCatalog, marker: 'MCP catalogue' },
];

beforeAll(() => {
  vi.stubGlobal('WebSocket', NoopSocket);
  setLocale('en');
});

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
  for (const page of pages) {
    it(`${page.name}: renders and has no critical axe violations`, async () => {
      window.location.hash = page.hash;
      const Page = page.component;
      render(() => (
        <ApiProvider api={api}>
          <HashRouter root={Layout}>
            <Route path={page.route} component={Page} />
          </HashRouter>
        </ApiProvider>
      ));
      await waitFor(() => expect(document.querySelector('main')?.textContent).toContain(page.marker), {
        timeout: 5000,
      });
      assertFocusInvariants(document.body);
      // jsdom has no layout engine: contrast is checked by gen_tokens.py --check.
      const results = await axe.run(document.body, {
        resultTypes: ['violations'],
        rules: { 'color-contrast': { enabled: false } },
      });
      const critical = results.violations.filter((violation) => violation.impact === 'critical');
      expect(critical.map((violation) => `${violation.id}: ${violation.help}`)).toEqual([]);
    });
  }
});
