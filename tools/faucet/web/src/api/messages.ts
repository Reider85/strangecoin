import type { FaucetFailure } from './client';

type T = (key: string, vars?: Record<string, string>) => string;

const KNOWN = new Set([
  'rate_limited',
  'captcha_failed',
  'chain_mismatch',
  'invalid_address',
  'wallet_low',
  'upstream_unavailable',
  'bad_config',
  'internal_error',
  'agent_funding_failed',
]);

/** Stable backend codes -> human-readable text. Raw JSON/messages never leak. */
export function humanMessage(t: T, failure: FaucetFailure): string {
  if (!KNOWN.has(failure.code)) return t('error.unknown');
  if (failure.code === 'rate_limited') {
    const hours = Math.max(1, Math.ceil((failure.retryAfterSec ?? 0) / 3600));
    return t('error.rate_limited', {
      scope: t(`label.scope.${failure.scope()}`),
      hours: String(hours),
    });
  }
  return t(`error.${failure.code}`);
}
