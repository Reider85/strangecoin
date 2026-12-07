import { describe, expect, it } from 'vitest';
import { FaucetClient, FaucetFailure } from '../src/api/client';
import { humanMessage } from '../src/api/messages';
import { config, status, success, TXID } from './fixtures';

describe('faucet API client', () => {
  it('requests /status and /fund against the configured base URL', async () => {
    const calls: Array<[string, RequestInit | undefined]> = [];
    const fetchImpl = (async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push([String(input), init]);
      const body = String(input).endsWith('/status') ? status : success;
      return new Response(JSON.stringify(body), { status: 200 });
    }) as typeof fetch;
    const api = new FaucetClient({ ...config, faucetBaseUrl: 'http://127.0.0.1:8548/' }, fetchImpl);
    expect(await api.status()).toEqual(status);
    expect(await api.fund('rsc1abc', 'tok')).toEqual(success);
    expect(calls.map(([url]) => url)).toEqual([
      'http://127.0.0.1:8548/status',
      'http://127.0.0.1:8548/fund',
    ]);
    expect(JSON.parse(String(calls[1][1]?.body))).toEqual({ address: 'rsc1abc', captcha_token: 'tok' });
  });

  it('maps stable backend codes to typed failures', async () => {
    const fetchImpl = (async () =>
      new Response(
        JSON.stringify({ error: 'rate_limited', message: 'rate limited (address): retry after 86400s', retry_after_sec: 86400 }),
        { status: 429, headers: { 'retry-after': '86400' } },
      )) as typeof fetch;
    await expect(new FaucetClient(config, fetchImpl).fund('rsc1abc', '')).rejects.toMatchObject({
      code: 'rate_limited',
      status: 429,
      retryAfterSec: 86400,
    });
  });

  it('extracts the quota scope from the backend message', () => {
    const failure = new FaucetFailure('rate_limited', 'rate limited (address): retry after 10s', 429, 10);
    expect(failure.scope()).toBe('address');
    expect(
      humanMessage((key, vars) => (vars ? `${key}(${vars.scope ?? ''},${vars.hours ?? ''})` : key), failure),
    ).toBe('error.rate_limited(label.scope.address,1)');
  });

  it('never surfaces raw JSON for unknown codes or transport failures', async () => {
    const fetchImpl = (async () => new Response('{"unexpected":"payload"}', { status: 502 })) as typeof fetch;
    const failure = await new FaucetClient(config, fetchImpl).status().catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(FaucetFailure);
    expect(humanMessage((key) => `human:${key}`, failure as FaucetFailure)).toBe('human:error.internal_error');
    expect(TXID.startsWith('0x')).toBe(true);
  });
});
