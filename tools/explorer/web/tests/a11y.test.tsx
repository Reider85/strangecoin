import { cleanup, render, waitFor } from '@solidjs/testing-library';
import axe from 'axe-core';
import { HashRouter, Route } from '@solidjs/router';
import { afterEach, describe, expect, it } from 'vitest';
import { ApiProvider } from '../src/api/context';
import { Layout } from '../src/components/Layout';
import { AddressPage } from '../src/pages/AddressPage';
import { BlockPage } from '../src/pages/BlockPage';
import { ContractPage } from '../src/pages/ContractPage';
import { Overview } from '../src/pages/Overview';
import { SearchPage } from '../src/pages/SearchPage';
import { TxPage } from '../src/pages/TxPage';
import { ALICE, fixtureApi, HASH, TXID } from './fixtures';

const pages = [
  { name: 'overview', hash: '#/', route: '/', component: Overview },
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
