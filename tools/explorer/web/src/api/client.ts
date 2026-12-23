import type { AppConfig } from '../config';
import type {
  AddressView,
  ApiErrorBody,
  BlockSummary,
  ContractView,
  EventView,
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
  UserOpsView,
  WitnessResponse,
} from '../types';

export class ApiFailure extends Error {
  constructor(
    readonly code: string,
    message: string,
    readonly status: number,
  ) {
    super(message);
    this.name = 'ApiFailure';
  }
}

export interface EventsQuery {
  contract?: string;
  topic?: string;
  from_block?: number;
  to_block?: number;
  cursor?: number;
  limit?: number;
}

export interface ExplorerApi {
  health(): Promise<HealthView>;
  blocks(cursor?: number, limit?: number): Promise<Page<BlockSummary>>;
  blockTxs(selector: string, cursor?: number, limit?: number): Promise<Page<TxSummary>>;
  tx(txid: string): Promise<TxDetail>;
  address(address: string): Promise<AddressView>;
  contract(address: string): Promise<ContractView>;
  events(query?: EventsQuery): Promise<EventsView>;
  fees(): Promise<FeeView>;
  userops(cursor?: number, limit?: number): Promise<UserOpsView>;
  userop(hash: string): Promise<UserOpDetail>;
  paymaster(address: string, agent?: string): Promise<PaymasterView>;
  search(query: string): Promise<SearchResponse>;
  tip(): Promise<TipView | null>;
  witness(height: number | 'latest'): Promise<WitnessResponse | null>;
  rpcAvailable(): boolean;
}

/** The facade's block_by_hash does not strip 0x; the backend handler does. */
export function normalizeBlockSelector(selector: string): string {
  const trimmed = selector.trim();
  if (/^\d+$/.test(trimmed)) return trimmed;
  const hex = trimmed.startsWith('0x') ? trimmed.slice(2) : trimmed;
  if (/^[0-9a-fA-F]{64}$/.test(hex)) return hex.toLowerCase();
  throw new ApiFailure('invalid_params', 'Use a height or a 32-byte hash', 400);
}

export function isBlockHash(selector: string): boolean {
  return !/^\d+$/.test(selector.trim());
}

export class ExplorerClient implements ExplorerApi {
  constructor(
    private readonly config: AppConfig,
    // `fetch` must be bound: an unbound reference called as this.fetchImpl()
    // throws "Illegal invocation" in a real browser (BF-S4-P06 e2e).
    private readonly fetchImpl: typeof fetch = globalThis.fetch.bind(globalThis),
  ) {}

  rpcAvailable(): boolean {
    return this.config.rpcUrl !== null && this.config.rpcUrl.length > 0;
  }

  private async request<T>(path: string, params?: URLSearchParams): Promise<T> {
    const base = this.config.apiBaseUrl.replace(/\/$/, '');
    const url = `${base}/api/v1/${path}${params ? `?${params.toString()}` : ''}`;
    const response = await this.fetchImpl(url, { headers: { accept: 'application/json' } });
    if (!response.ok) {
      let body: ApiErrorBody | null = null;
      try {
        body = (await response.json()) as ApiErrorBody;
      } catch {
        // Fall through to the generic typed error below.
      }
      throw new ApiFailure(
        body?.error?.code ?? 'internal_error',
        body?.error?.message ?? `HTTP ${response.status}`,
        response.status,
      );
    }
    return (await response.json()) as T;
  }

  health(): Promise<HealthView> {
    const base = this.config.apiBaseUrl.replace(/\/$/, '');
    return this.fetchImpl(`${base}/health`).then((response) => {
      if (!response.ok) throw new ApiFailure('internal_error', `HTTP ${response.status}`, response.status);
      return response.json() as Promise<HealthView>;
    });
  }

  blocks(cursor?: number, limit?: number): Promise<Page<BlockSummary>> {
    const params = new URLSearchParams();
    if (cursor !== undefined) params.set('cursor', String(cursor));
    if (limit !== undefined) params.set('limit', String(limit));
    return this.request<Page<BlockSummary>>('blocks', params);
  }

  blockTxs(selector: string, cursor?: number, limit?: number): Promise<Page<TxSummary>> {
    const params = new URLSearchParams();
    if (cursor !== undefined) params.set('cursor', String(cursor));
    if (limit !== undefined) params.set('limit', String(limit));
    return this.request<Page<TxSummary>>(`blocks/${encodeURIComponent(normalizeBlockSelector(selector))}/txs`, params);
  }

  tx(txid: string): Promise<TxDetail> {
    return this.request<TxDetail>(`txs/${encodeURIComponent(txid)}`);
  }

  address(address: string): Promise<AddressView> {
    return this.request<AddressView>(`addresses/${encodeURIComponent(address)}`);
  }

  contract(address: string): Promise<ContractView> {
    return this.request<ContractView>(`contracts/${encodeURIComponent(address)}`);
  }

  events(query: EventsQuery = {}): Promise<EventsView> {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined) params.set(key, String(value));
    }
    return this.request<EventsView>('events', params);
  }

  fees(): Promise<FeeView> {
    return this.request<FeeView>('fees');
  }

  userops(cursor?: number, limit?: number): Promise<UserOpsView> {
    const params = new URLSearchParams();
    if (cursor !== undefined) params.set('cursor', String(cursor));
    if (limit !== undefined) params.set('limit', String(limit));
    return this.request<UserOpsView>('userops', params);
  }

  userop(hash: string): Promise<UserOpDetail> {
    return this.request<UserOpDetail>(`userops/${encodeURIComponent(hash)}`);
  }

  paymaster(address: string, agent?: string): Promise<PaymasterView> {
    const params = new URLSearchParams();
    if (agent) params.set('agent', agent);
    return this.request<PaymasterView>(`paymaster/${encodeURIComponent(address)}`, params);
  }

  search(query: string): Promise<SearchResponse> {
    const params = new URLSearchParams();
    params.set('q', query);
    return this.request<SearchResponse>('search', params);
  }

  async rpcCall<T>(method: string, params: unknown[] = []): Promise<T | null> {
    if (!this.rpcAvailable()) return null;
    const response = await this.fetchImpl(this.config.rpcUrl as string, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    if (!response.ok) throw new ApiFailure('internal_error', `RPC HTTP ${response.status}`, response.status);
    const body = (await response.json()) as {
      result?: T;
      error?: { code: number; message: string };
    };
    if (body.error) throw new ApiFailure(`rpc_${body.error.code}`, body.error.message, 200);
    return body.result ?? null;
  }

  tip(): Promise<TipView | null> {
    return this.rpcCall<TipView>('sc_getTip');
  }

  witness(height: number | 'latest'): Promise<WitnessResponse | null> {
    return this.rpcCall<WitnessResponse>('sc_getWitness', [
      typeof height === 'number' ? `0x${height.toString(16)}` : 'latest',
    ]);
  }
}

export function eventsForTx(events: EventView[], txid: string): EventView[] {
  return events.filter((event) => event.tx_hash.toLowerCase() === txid.toLowerCase());
}
