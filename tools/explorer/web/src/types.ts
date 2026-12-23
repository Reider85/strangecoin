export interface Page<T> {
  items: T[];
  next_cursor: string | null;
  limit: number;
  truncated: boolean;
}

export interface BlockSummary {
  height: number;
  hash: string;
  parent_hash: string;
  timestamp: number;
  tx_count: number;
  state_root: string;
  transactions_root: string;
  size: number;
  gas_used: number;
  gas_limit: number;
  gas_target: number;
  base_fee_per_gas: number;
  gas_source: 'receipts' | 'reservations';
}

export interface FeeBreakdown {
  max_fee_per_gas: number;
  max_priority_fee_per_gas: number;
  base_fee_per_gas: number;
  effective_gas_price: number;
  gas_used: number;
  burned_fee: number;
  miner_tip: number;
  available: boolean;
}

export interface FeeView {
  active: boolean;
  oldest_block: number | null;
  base_fee_per_gas: number[];
  gas_used_ratio: string[];
  reward: number[][];
  presets: { low: number; standard: number; high: number; base_fee_per_gas: number };
  burn_total: number;
  reward_split: { burned: number; miner: number };
  window_blocks: number;
  source: 'receipts' | 'reservations';
}

export interface TxSummary {
  txid: string;
  height: number | null;
  index: number | null;
  kind: 'transfer' | 'create' | 'call';
  from: string;
  to: string | null;
  value: number;
  nonce: number;
}

export interface ReceiptView {
  status: 'success' | 'reverted' | 'out_of_gas' | 'failed';
  gas_used: number;
  log_count: number;
}

export interface TxDetail extends TxSummary {
  block_hash: string | null;
  input: string;
  gas_limit: number;
  receipt: ReceiptView | null;
  receipt_available: boolean;
  fee_breakdown: FeeBreakdown;
  sponsor?: SponsorBadge | null;
}

export interface SponsorBadge {
  sponsored: boolean;
  paymaster: string | null;
  op_hash: string | null;
}

export interface UserOpView {
  hash: string;
  sender: string | null;
  nonce: number | null;
  max_fee_per_gas: number;
  max_priority_fee_per_gas: number;
  state: 'submitted' | 'pooled' | 'bundled' | 'included' | 'rejected';
  height: number;
  reason: string | null;
  sponsor: string | null;
  receipt_available: boolean;
}

export interface UserOpsView {
  items: UserOpView[];
  next_cursor: number | null;
  limit: number;
  source: 'pool+lifecycle' | 'pool-only';
  historical_available: boolean;
}

export interface UserOpDetail {
  hash: string;
  pool: UserOpView | null;
  lifecycle: UserOpView[];
  receipt: ReceiptView | null;
  sponsor: SponsorBadge | null;
  historical_available: boolean;
}

export interface PaymasterView {
  address: string;
  contract: string | null;
  enabled: boolean;
  deposit_floor: number;
  quota_window_blocks: number;
  per_agent_quota: number;
  agent: string | null;
  agent_deposit: number | null;
  quota_used: number | null;
  policy_available: boolean;
  deposit_available: boolean;
  quota_available: boolean;
  source: 'chain+config' | 'config-only' | 'unavailable';
}

export interface ScanInfo {
  max_blocks: number;
  truncated: boolean;
}

export interface AddressView {
  address: string;
  balance: number;
  nonce: number;
  account_type: 'eoa' | 'contract' | 'unknown';
  chain_id: number;
  txs: TxSummary[];
  scan: ScanInfo;
  address_index_available: boolean;
}

export interface ContractView {
  address: string;
  code_size: number;
  code_hash: string | null;
  storage_root: string | null;
  abi: string | null;
  abi_available: boolean;
  source_verified: boolean;
  verification_available: boolean;
}

export interface EventView {
  address: string;
  topics: string[];
  data: string;
  block_number: number;
  tx_hash: string;
  log_index: number;
}

export interface EventsView {
  items: EventView[];
  next_cursor: string | null;
  limit: number;
  historical_available: boolean;
}

export interface SearchHit {
  kind: 'tx' | 'block' | 'address';
  id: string;
  url: string;
  height: number | null;
  scan_truncated: boolean;
}

export interface SearchResponse {
  query: string;
  hit: SearchHit | null;
}

export interface HealthView {
  status: string;
  version: string;
  chain_id: number;
  tip: number | null;
}

export interface TipView {
  height: number;
  hash: string;
  chainId: number;
  stateRoot: string;
  transactionsRoot: string;
}

export interface WitnessResponse {
  height: number;
  formatVersion: number;
  witness: string;
}

export interface ApiErrorBody {
  error: { code: string; message: string };
}
