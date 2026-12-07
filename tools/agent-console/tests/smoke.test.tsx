import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { cleanup, render, waitFor } from '@solidjs/testing-library';
import { HashRouter, Route } from '@solidjs/router';
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { ConsoleClient } from '../src/api/client';
import { ApiProvider } from '../src/api/context';
import { Layout } from '../src/components/Layout';
import { setLocale } from '../src/i18n';
import { AcpInspector } from '../src/pages/AcpInspector';
import { Activity } from '../src/pages/Activity';
import { Escrow } from '../src/pages/Escrow';
import { McpCatalog } from '../src/pages/McpCatalog';
import { Playground } from '../src/pages/Playground';
import { graphqlResponse, rpcResponse } from './fixtures';

// The recorded GraphQL/RPC responses from the two-agent e2e are served over
// real node:http, so smoke tests exercise fetch → decode → render.
const server = createServer((request, response) => {
  void (async () => {
    const chunks: Buffer[] = [];
    for await (const chunk of request) chunks.push(chunk as Buffer);
    const body = JSON.parse(Buffer.concat(chunks).toString()) as {
      query?: string;
      method?: string;
      params?: unknown;
    };
    let payload: unknown = null;
    if (request.url === '/graphql' && body.query) payload = graphqlResponse(body.query);
    else if (request.url === '/rpc' && body.method) payload = { result: rpcResponse(body.method, body.params) };
    response.writeHead(payload === null ? 404 : 200, { 'content-type': 'application/json' });
    response.end(JSON.stringify(payload));
  })();
});

class NoopSocket {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  send() {}
  close() {}
}

let api: ConsoleClient;

beforeAll(async () => {
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = (server.address() as AddressInfo).port;
  api = new ConsoleClient({
    graphqlUrl: `http://127.0.0.1:${port}/graphql`,
    agentRpcUrl: `http://127.0.0.1:${port}/rpc`,
    // Fixed host: snapshots must not depend on the ephemeral test server port.
    explorerApiBaseUrl: 'http://explorer.test',
    mcpHttpUrl: null,
  });
  vi.stubGlobal('WebSocket', NoopSocket);
  setLocale('en');
});

afterAll(() => {
  vi.unstubAllGlobals();
  server.close();
});

afterEach(() => {
  cleanup();
  document.body.innerHTML = '';
});

const pages = [
  { name: 'activity', hash: '#/', route: '/', component: Activity, marker: 'Activity feed' },
  { name: 'acp', hash: '#/acp', route: '/acp', component: AcpInspector, marker: 'ACP inspector' },
  { name: 'escrow', hash: '#/escrow', route: '/escrow', component: Escrow, marker: 'Escrow monitor' },
  { name: 'playground', hash: '#/playground', route: '/playground', component: Playground, marker: 'agent_* playground' },
  { name: 'mcp', hash: '#/mcp', route: '/mcp', component: McpCatalog, marker: 'MCP catalogue' },
];

describe('five-page HTTP smoke against recorded S4-ui-P02 responses', () => {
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
      await waitFor(() => expect(document.querySelector('main')?.textContent).toContain(page.marker), {
        timeout: 5000,
      });
      await waitFor(
        () => expect(document.querySelector('[data-testid="loading"], [data-testid="skeleton"]')).toBeNull(),
        { timeout: 5000 },
      );
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(document.querySelector('main')?.innerHTML).toMatchSnapshot();
    });
  }
});
