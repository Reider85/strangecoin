import type { EventsQuery, ExplorerApi } from '../src/api/client';
import type {
  AddressView,
  BlockSummary,
  ContractView,
  EventsView,
  FeeView,
  HealthView,
  Page,
  PaymasterView,
  SearchResponse,
  TipView,
  TxDetail,
  TxSummary,
  UserOpDetail,
  UserOpView,
  UserOpsView,
  WitnessResponse,
} from '../src/types';

export const HASH = `0x${'b'.repeat(64)}`;
export const TXID = `0x${'f'.repeat(64)}`;
export const ALICE = 'sc1alice';
export const BOB = 'sc1bob';

export const block: BlockSummary = {
  height: 50,
  hash: HASH,
  parent_hash: `0x${'a'.repeat(64)}`,
  timestamp: 100,
  tx_count: 1,
  state_root: `0x${'1'.repeat(64)}`,
  transactions_root: `0x${'2'.repeat(64)}`,
  size: 123,
  gas_used: 21000,
  gas_limit: 1000000,
  gas_target: 500000,
  base_fee_per_gas: 512,
  gas_source: 'receipts',
};

export const tx: TxSummary = {
  txid: TXID,
  height: 50,
  index: 0,
  kind: 'transfer',
  from: ALICE,
  to: BOB,
  value: 100,
  nonce: 3,
};

export const detail: TxDetail = {
  ...tx,
  block_hash: HASH,
  input: '0x',
  gas_limit: 21000,
  receipt: { status: 'success', gas_used: 21000, log_count: 0 },
  receipt_available: true,
  fee_breakdown: {
    max_fee_per_gas: 516,
    max_priority_fee_per_gas: 4,
    base_fee_per_gas: 512,
    effective_gas_price: 516,
    gas_used: 21000,
    burned_fee: 10752000,
    miner_tip: 84000,
    available: true,
  },
  sponsor: null,
};

export const OP_HASH = `0x${'c'.repeat(64)}`;
export const PAYMASTER = 'sc1paymaster';

export const userOpRow: UserOpView = {
  hash: OP_HASH,
  sender: ALICE,
  nonce: 7,
  max_fee_per_gas: 516,
  max_priority_fee_per_gas: 4,
  state: 'pooled',
  height: 50,
  reason: null,
  sponsor: PAYMASTER,
  receipt_available: false,
};

export const userops: UserOpsView = {
  items: [
    userOpRow,
    { ...userOpRow, state: 'rejected', height: 49, reason: 'QuotaExceeded', sponsor: null },
  ],
  next_cursor: null,
  limit: 20,
  source: 'pool+lifecycle',
  historical_available: true,
};

export const userop: UserOpDetail = {
  hash: OP_HASH,
  pool: userOpRow,
  lifecycle: [
    { ...userOpRow, state: 'submitted', height: 49 },
    userOpRow,
  ],
  receipt: null,
  sponsor: { sponsored: true, paymaster: PAYMASTER, op_hash: OP_HASH },
  historical_available: true,
};

export const paymaster: PaymasterView = {
  address: PAYMASTER,
  contract: PAYMASTER,
  enabled: true,
  deposit_floor: 1000,
  quota_window_blocks: 2016,
  per_agent_quota: 10,
  agent: ALICE,
  agent_deposit: 5000,
  quota_used: 2,
  policy_available: true,
  deposit_available: true,
  quota_available: true,
  source: 'chain+config',
};

export const fees: FeeView = {
  active: true,
  oldest_block: 48,
  base_fee_per_gas: [512, 512, 512],
  gas_used_ratio: ['0.0210', '0.0210', '0.0210'],
  reward: [[2, 4, 6], [2, 4, 6], [2, 4, 6]],
  presets: { low: 514, standard: 516, high: 518, base_fee_per_gas: 512 },
  burn_total: 32256000,
  reward_split: { burned: 32256000, miner: 252000 },
  window_blocks: 3,
  source: 'receipts',
};

export const address: AddressView = {
  address: ALICE,
  balance: 1000,
  nonce: 5,
  account_type: 'eoa',
  chain_id: 3,
  txs: [tx],
  scan: { max_blocks: 1000, truncated: false },
  address_index_available: false,
};

export const contract: ContractView = {
  address: BOB,
  code_size: 64,
  code_hash: `0x${'3'.repeat(64)}`,
  storage_root: null,
  abi: null,
  abi_available: false,
  source_verified: false,
  verification_available: false,
};

export const health: HealthView = { status: 'healthy', version: '4.0.0', chain_id: 3, tip: 50 };

export const tip: TipView = {
  height: 50,
  hash: HASH,
  chainId: 3,
  stateRoot: `0x${'1'.repeat(64)}`,
  transactionsRoot: `0x${'2'.repeat(64)}`,
};

export const witness: WitnessResponse = {
  height: 50,
  formatVersion: 1,
  witness: `0x${'9'.repeat(128)}`,
};

export const events: EventsView = {
  items: [],
  next_cursor: null,
  limit: 20,
  historical_available: false,
};

export function searchResponse(query: string): SearchResponse {
  if (/^0x[0-9a-fA-F]{64}$/.test(query)) {
    const kind = query.toLowerCase() === TXID.toLowerCase() ? 'tx' : 'block';
    return {
      query,
      hit: { kind, id: query, url: kind === 'tx' ? `/tx/${query}` : `/block/${query}`, height: 50, scan_truncated: false },
    };
  }
  if (/^\d+$/.test(query)) {
    return { query, hit: { kind: 'block', id: query, url: `/block/${query}`, height: Number(query), scan_truncated: false } };
  }
  if (query.startsWith('sc1') || query.startsWith('tsc1') || query.startsWith('rsc1')) {
    return { query, hit: { kind: 'address', id: query, url: `/address/${query}`, height: null, scan_truncated: true } };
  }
  return { query, hit: null };
}

export function fixtureApi(withRpc = true): ExplorerApi {
  return {
    health: async () => health,
    blocks: async (cursor, limit) => ({
      items: cursor && cursor > block.height ? [] : [block],
      next_cursor: null,
      limit: limit ?? 20,
      truncated: false,
    }) as Page<BlockSummary>,
    blockTxs: async (_selector, cursor, limit) => ({
      items: [tx],
      next_cursor: null,
      limit: limit ?? 20,
      truncated: false,
    }) as Page<TxSummary>,
    tx: async () => detail,
    address: async () => address,
    contract: async () => contract,
    events: async (_query?: EventsQuery) => events,
    fees: async () => fees,
    userops: async () => userops,
    userop: async () => userop,
    paymaster: async () => paymaster,
    search: async (query) => searchResponse(query),
    tip: async () => tip,
    witness: async () => witness,
    rpcAvailable: () => withRpc,
  };
}
