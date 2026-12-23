import { describe, expect, it } from 'vitest';
import { ApiFailure, ExplorerClient, eventsForTx, normalizeBlockSelector } from '../src/api/client';
import { fees, HASH, OP_HASH, paymaster, PAYMASTER, TXID, userop, userops, witness } from './fixtures';

function client(config: { apiBaseUrl?: string; rpcUrl?: string | null } = {}, onCall?: (url: string, init?: RequestInit) => void) {
  const fetchImpl = (async (input: RequestInfo | URL, init?: RequestInit) => {
    onCall?.(String(input), init);
    const url = String(input);
    if (url.endsWith('/health')) return new Response(JSON.stringify({ status: 'healthy' }), { status: 200 });
    if (url.includes('sc_getWitness')) return new Response(JSON.stringify({ result: witness }), { status: 200 });
    if (url.endsWith('/api/v1/fees')) return new Response(JSON.stringify(fees), { status: 200 });
    if (url.includes('/api/v1/userops/')) return new Response(JSON.stringify(userop), { status: 200 });
    if (url.startsWith('/api/v1/userops')) return new Response(JSON.stringify(userops), { status: 200 });
    if (url.startsWith('/api/v1/paymaster/')) return new Response(JSON.stringify(paymaster), { status: 200 });
    return new Response(JSON.stringify({ items: [], next_cursor: null, limit: 20, truncated: false }), { status: 200 });
  }) as typeof fetch;
  return new ExplorerClient({ apiBaseUrl: '', rpcUrl: null, ...config }, fetchImpl);
}

describe('explorer API client', () => {
  it('normalizes block selectors and strips 0x before the hash endpoint', () => {
    expect(normalizeBlockSelector('7')).toBe('7');
    expect(normalizeBlockSelector(`0x${HASH.slice(2)}`)).toBe(HASH.slice(2).toLowerCase());
    expect(() => normalizeBlockSelector('nope')).toThrow(ApiFailure);
  });

  it('encodes pagination and sends the bare hash to /blocks/{hash}/txs', async () => {
    const calls: string[] = [];
    await client({}, (url) => calls.push(url)).blockTxs(HASH, 4, 10);
    expect(calls[0]).toBe(`/api/v1/blocks/${HASH.slice(2)}/txs?cursor=4&limit=10`);
  });

  it('maps typed explorer errors', async () => {
    const failing = new ExplorerClient(
      { apiBaseUrl: '', rpcUrl: null },
      (async () =>
        new Response(JSON.stringify({ error: { code: 'rate_limited', message: 'slow down' } }), {
          status: 429,
        })) as typeof fetch,
    );
    await expect(failing.search('abc')).rejects.toMatchObject({ code: 'rate_limited', status: 429 });
  });

  it('sends sc_getWitness only when an RPC URL is configured', async () => {
    const calls: string[] = [];
    expect(await client().witness(50)).toBeNull();
    await client({ rpcUrl: 'http://127.0.0.1:8545' }, (url, init) => {
      calls.push(url);
      expect(JSON.parse(String(init?.body)).method).toBe('sc_getWitness');
    }).witness(50);
    expect(calls).toEqual(['http://127.0.0.1:8545']);
  });

  it('reads the deterministic fee-history endpoint', async () => {
    const calls: string[] = [];
    const result = await client({}, (url) => calls.push(url)).fees();
    expect(calls[0]).toBe('/api/v1/fees');
    expect(result).toEqual(fees);
  });

  it('reads UserOp lifecycle and paymaster quota endpoints', async () => {
    const calls: string[] = [];
    const api = client({}, (url) => calls.push(url));
    expect(await api.userops(2, 5)).toEqual(userops);
    expect(await api.userop(OP_HASH)).toEqual(userop);
    expect(await api.paymaster(PAYMASTER, HASH)).toEqual(paymaster);
    expect(calls).toEqual([
      '/api/v1/userops?cursor=2&limit=5',
      `/api/v1/userops/${OP_HASH}`,
      `/api/v1/paymaster/${PAYMASTER}?agent=${HASH}`,
    ]);
  });

  it('filters events by txid case-insensitively', () => {
    const events = [
      { tx_hash: TXID.toUpperCase(), log_index: 0 },
      { tx_hash: `0x${'e'.repeat(64)}`, log_index: 1 },
    ] as never;
    expect(eventsForTx(events, TXID)).toHaveLength(1);
  });
});
