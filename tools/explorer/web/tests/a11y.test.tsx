import { cleanup, render, waitFor } from '@solidjs/testing-library';
import axe from 'axe-core';
import { HashRouter, Route } from '@solidjs/router';
import { afterEach, describe, expect, it } from 'vitest';
import { ApiProvider } from '../src/api/context';
import { Layout } from '../src/components/Layout';
import { AddressPage } from '../src/pages/AddressPage';
import { BlockPage } from '../src/pages/BlockPage';
import { ContractPage } from '../src/pages/ContractPage';
import { FeesPage } from '../src/pages/FeesPage';
import { Overview } from '../src/pages/Overview';
import { PaymasterPage } from '../src/pages/PaymasterPage';
import { SearchPage } from '../src/pages/SearchPage';
import { UserOpPage } from '../src/pages/UserOpPage';
import { UserOpsPage } from '../src/pages/UserOpsPage';
import { TxPage } from '../src/pages/TxPage';
import { ALICE, fixtureApi, HASH, OP_HASH, PAYMASTER, TXID } from './fixtures';

const pages = [
  { name: 'overview', hash: '#/', route: '/', component: Overview },
  { name: 'fees', hash: '#/fees', route: '/fees', component: FeesPage },
  { name: 'userops', hash: '#/userops', route: '/userops', component: UserOpsPage },
  { name: 'userop', hash: `#/userop/${OP_HASH}`, route: '/userop/:hash', component: UserOpPage },
  { name: 'paymaster', hash: `#/paymaster/${PAYMASTER}`, route: '/paymaster/:address', component: PaymasterPage },
  { name: 'block', hash: `#/block/${HASH}`, route: '/block/:selector', component: BlockPage },
  { name: 'transaction', hash: `#/tx/${TXID}`, route: '/tx/:txid', component: TxPage },
  { name: 'address', hash: `#/address/${ALICE}`, route: '/address/:address', component: AddressPage },
  { name: 'contract', hash: `#/contract/${ALICE}`, route: '/contract/:address', component: ContractPage },
  { name: 'search', hash: '#/search?q=50', route: '/search', component: SearchPage },
];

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
        <ApiProvider api={fixtureApi()}>
          <HashRouter root={Layout}>
            <Route path={page.route} component={Page} />
          </HashRouter>
        </ApiProvider>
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
