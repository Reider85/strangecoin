import { beforeAll, describe, expect, it } from 'vitest';
import { FaucetFailure } from '../src/api/client';
import { humanMessage } from '../src/api/messages';
import { setLocale, t } from '../src/i18n';

beforeAll(() => setLocale('en'));

describe('human-readable error surface (golden)', () => {
  it('is stable for every backend code', () => {
    const cases: Record<string, string> = {
      rate_limited: humanMessage(t, new FaucetFailure('rate_limited', 'rate limited (ip): retry after 86400s', 429, 86400)),
      captcha_failed: humanMessage(t, new FaucetFailure('captcha_failed', 'bad token', 400)),
      chain_mismatch: humanMessage(t, new FaucetFailure('chain_mismatch', 'chain 1', 400)),
      invalid_address: humanMessage(t, new FaucetFailure('invalid_address', 'bad bech32', 400)),
      wallet_low: humanMessage(t, new FaucetFailure('wallet_low', 'low', 503)),
      upstream_unavailable: humanMessage(t, new FaucetFailure('upstream_unavailable', 'rpc', 503)),
      bad_config: humanMessage(t, new FaucetFailure('bad_config', 'config', 400)),
      internal_error: humanMessage(t, new FaucetFailure('internal_error', 'json', 500)),
      agent_funding_failed: humanMessage(t, new FaucetFailure('agent_funding_failed', 'agent', 500)),
      unsupported_future_code: humanMessage(t, new FaucetFailure('unsupported_future_code', 'raw JSON', 500)),
    };
    expect(cases).toMatchSnapshot();
    for (const value of Object.values(cases)) {
      expect(value).not.toContain('raw JSON');
    }
  });
});
