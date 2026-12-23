export interface FaucetStatus {
  service: string;
  version: string;
  chain_id: number;
  node_chain_id: number;
  network: string;
  address: string;
  balance: number;
  min_balance: number;
  funds_available: boolean;
  amount_per_request: number;
  requests_per_ip_per_day: number;
  requests_per_address_per_day: number;
  captcha_required: boolean;
  utc_day: number;
  clock_scope: string;
  fee_sponsorship?: {
    sponsored: boolean;
    fees_paid_by: string;
    available: boolean;
    fee_market_active: boolean | null;
    gas_price_per_gas: number | null;
  };
}

export interface FundSuccess {
  txid: string;
  address: string;
  amount: number;
  chain_id: number;
}

export interface FaucetErrorBody {
  error: string;
  message: string;
  retry_after_sec: number | null;
}
