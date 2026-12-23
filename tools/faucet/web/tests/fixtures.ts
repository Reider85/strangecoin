import { FaucetFailure, type FaucetApi } from '../src/api/client';
import type { FaucetAppConfig } from '../src/config';
import type { FaucetStatus, FundSuccess } from '../src/types';

export const ADDRESS = `rsc1${'q'.repeat(39)}`;
export const TXID = `0x${'f'.repeat(64)}`;

export const config: FaucetAppConfig = {
  faucetBaseUrl: '',
  explorerUrl: '/explorer/',
  captchaProvider: null,
  captchaSiteKey: null,
};

export const status: FaucetStatus = {
  service: 'strangecoin-faucet',
  version: '1.0',
  chain_id: 3,
  node_chain_id: 3,
  network: 'regtest/devnet',
  address: `rsc1${'p'.repeat(39)}`,
  balance: 1000,
  min_balance: 1,
  funds_available: true,
  amount_per_request: 1000,
  requests_per_ip_per_day: 1,
  requests_per_address_per_day: 1,
  captcha_required: false,
  utc_day: 20_800,
  clock_scope: 'ops-service-only',
  fee_sponsorship: {
    sponsored: true,
    fees_paid_by: 'faucet_hot_wallet',
    available: true,
    fee_market_active: true,
    gas_price_per_gas: 516,
  },
};

export const success: FundSuccess = {
  txid: TXID,
  address: ADDRESS,
  amount: 1000,
  chain_id: 3,
};

export function fixtureApi(overrides: Partial<FaucetApi> = {}): FaucetApi {
  return {
    status: async () => status,
    fund: async () => success,
    ...overrides,
  };
}

export function failingApi(
  code: string,
  retryAfterSec: number | null = null,
  scope: 'ip' | 'address' = 'ip',
): FaucetApi {
  return fixtureApi({
    fund: async () => {
      throw new FaucetFailure(
        code,
        `rate limited (${scope}): retry after ${retryAfterSec ?? 0}s`,
        429,
        retryAfterSec,
      );
    },
  });
}
