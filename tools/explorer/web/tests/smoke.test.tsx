import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { cleanup, render, waitFor } from '@solidjs/testing-library';
import { HashRouter, Route } from '@solidjs/router';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { ExplorerClient } from '../src/api/client';
import { ApiProvider } from '../src/api/context';
import { setLocale } from '../src/i18n';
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
import {
  address, ALICE, block, contract, detail, events, fees, health, HASH,
  OP_HASH, paymaster, PAYMASTER, searchResponse, TXID, tx, userop, userops,
} from './fixtures';

// Recorded S4-core-P05 response shapes (explorer_api.yaml / types.rs), served over
// real HTTP so the SPA exercises the full fetch → decode → render path.
const server = createServer((request, response) => {
  const url = new URL(request.url ?? '/', 'http://127.0.0.1');
  let body: unknown = null;
  if (url.pathname === '/health') body = health;
  else if (url.pathname === '/api/v1/blocks') body = { items: [block], next_cursor: null, limit: 20, truncated: false };
  else if (/^\/api\/v1\/blocks\/[^/]+\/txs$/.test(url.pathname)) {
    body = { items: [tx], next_cursor: null, limit: 20, truncated: false };
  } else if (url.pathname.startsWith('/api/v1/txs/')) body = detail;
  else if (url.pathname.startsWith('/api/v1/addresses/')) body = address;
  else if (url.pathname.startsWith('/api/v1/contracts/')) body = contract;
  else if (url.pathname === '/api/v1/events') body = events;
  else if (url.pathname === '/api/v1/fees') body = fees;
  else if (url.pathname === '/api/v1/userops') body = userops;
  else if (url.pathname.startsWith('/api/v1/userops/')) body = userop;
  else if (url.pathname.startsWith('/api/v1/paymaster/')) body = paymaster;
  else if (url.pathname === '/api/v1/search') body = searchResponse(url.searchParams.get('q') ?? '');
  response.writeHead(body === null ? 404 : 200, { 'content-type': 'application/json' });
  response.end(JSON.stringify(body));
});

let api: ExplorerClient;

beforeAll(async () => {
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = (server.address() as AddressInfo).port;
  api = new ExplorerClient({ apiBaseUrl: `http://127.0.0.1:${port}`, rpcUrl: null });
  setLocale('en');
});

afterAll(() => server.close());

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

const pages = [
  { name: 'overview', hash: '#/', route: '/', component: Overview, marker: 'Network overview' },
  { name: 'fees', hash: '#/fees', route: '/fees', component: FeesPage, marker: 'Fee market' },
  { name: 'userops', hash: '#/userops', route: '/userops', component: UserOpsPage, marker: 'UserOp lifecycle' },
  { name: 'userop', hash: `#/userop/${OP_HASH}`, route: '/userop/:hash', component: UserOpPage, marker: 'UserOperation' },
  { name: 'paymaster', hash: `#/paymaster/${PAYMASTER}`, route: '/paymaster/:address', component: PaymasterPage, marker: 'Paymaster' },
  { name: 'block', hash: `#/block/${HASH}`, route: '/block/:selector', component: BlockPage, marker: 'Block' },
  { name: 'transaction', hash: `#/tx/${TXID}`, route: '/tx/:txid', component: TxPage, marker: 'Transaction' },
  { name: 'address', hash: `#/address/${ALICE}`, route: '/address/:address', component: AddressPage, marker: '1000' },
  { name: 'contract', hash: `#/contract/${ALICE}`, route: '/contract/:address', component: ContractPage, marker: 'Contract' },
  { name: 'search', hash: '#/search?q=50', route: '/search', component: SearchPage, marker: 'Block' },
];

describe('ten-page HTTP smoke against recorded REST responses', () => {
  for (const page of pages) {
    it(`${page.name}: fetch → decode → render`, async () => {
      window.location.hash = page.hash;
      const Page = page.component;
      render(() => (
        <ApiProvider api={api}>
          <HashRouter root={Layout}>
            <Route path={page.route} component={Page} />
          </HashRouter>
        </ApiProvider>
      ));
      await waitFor(() => expect(document.querySelector('main')?.textContent).toContain(page.marker), { timeout: 5000 });
      await waitFor(
        () => expect(document.querySelector('[data-testid="loading"], [data-testid="skeleton"]')).toBeNull(),
        { timeout: 5000 },
      );
      await new Promise((resolve) => setTimeout(resolve, 20));
      if (page.name === 'fees') {
        // BF-S5-004: oldest_block is a fee-window height, not the miner tip.
        const labels = Array.from(document.querySelectorAll('dt')).map((node) => node.textContent);
        expect(labels).toContain('Oldest block');
        expect(labels).toContain('Miner tip');
        expect(labels).not.toContain('Tip');
        expect(document.querySelector('dd[data-testid="field-Oldest block"]')?.textContent).toBe('48');
      }
      expect(document.querySelector('main')?.innerHTML).toMatchSnapshot();
    });
  }
});
