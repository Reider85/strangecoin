import type { AgentActivityItem, AgentBalance } from './generated/types.js';

export type JsonRpcValue = unknown;

export interface JsonRpcResponse<T = JsonRpcValue> {
  jsonrpc: string;
  id: number;
  result?: T;
  error?: { code: number; message: string };
  signature?: string;
  signer?: string;
}

/** Typed SDK failures. `kind` is stable across Rust/TS/Python SDKs. */
export class SdkError extends Error {
  readonly kind: string;
  readonly code?: number;
  constructor(kind: string, message: string, code?: number) {
    super(message);
    this.name = 'SdkError';
    this.kind = kind;
    this.code = code;
  }
}

/** Transport seam: the SDK never opens a socket on its own in tests. */
export interface Transport {
  post(
    method: string,
    params: JsonRpcValue,
    id: number,
    bearer?: string,
  ): Promise<JsonRpcResponse>;
}

/** Default HTTP/1.1 JSON-RPC transport over the platform `fetch` (Node 18+). */
export function httpTransport(url: string): Transport {
  return {
    async post(method, params, id, bearer) {
      const response = await fetch(url, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
        },
        body: JSON.stringify({ jsonrpc: '2.0', id, method, params }),
      });
      if (!response.ok) {
        throw new SdkError('Rpc', `http ${response.status}`, response.status);
      }
      return (await response.json()) as JsonRpcResponse;
    },
  };
}

export function unwrap<T>(response: JsonRpcResponse<T>): T {
  if (response.error) {
    throw new SdkError('Rpc', response.error.message, response.error.code);
  }
  if (response.result === undefined) {
    throw new SdkError('InvalidResponse', 'response has no result');
  }
  return response.result;
}

/** Canonical JSON (sorted keys, compact) — the ACP/MCP signing payload. */
export function canonicalJson(value: JsonRpcValue): string {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    const obj = value as Record<string, JsonRpcValue>;
    return `{${Object.keys(obj)
      .sort()
      .map((key) => `${JSON.stringify(key)}:${canonicalJson(obj[key])}`)
      .join(',')}}`;
  }
  return JSON.stringify(value);
}

export function quantity(value: JsonRpcValue): bigint {
  if (typeof value !== 'string' || !value.startsWith('0x')) {
    throw new SdkError('InvalidResponse', 'quantity has no 0x prefix');
  }
  return BigInt(value);
}

export class RpcClient {
  private nextId = 1;
  constructor(private readonly transport: Transport) {}

  async call(
    method: string,
    params: JsonRpcValue[] = [],
    bearer?: string,
  ): Promise<JsonRpcValue> {
    const id = this.nextId++;
    return unwrap(await this.transport.post(method, params, id, bearer));
  }

  async chainId(): Promise<bigint> {
    return quantity(await this.call('eth_chainId'));
  }

  async blockNumber(): Promise<bigint> {
    return quantity(await this.call('eth_blockNumber'));
  }

  async getBalance(address: string, tag = 'latest'): Promise<bigint> {
    return quantity(await this.call('eth_getBalance', [address, tag]));
  }

  async getTransactionCount(address: string, tag = 'latest'): Promise<bigint> {
    return quantity(await this.call('eth_getTransactionCount', [address, tag]));
  }

  async sendRawTransaction(rawHex: string): Promise<string> {
    const result = await this.call('eth_sendRawTransaction', [rawHex]);
    if (typeof result !== 'string') {
      throw new SdkError('InvalidResponse', 'sendRawTransaction returned non-string');
    }
    return result;
  }

  /** agent_* methods are live on the opt-in :9002 listener since AI-P06. */
  async agentCall(
    method: string,
    params: JsonRpcValue[],
    bearer?: string,
  ): Promise<JsonRpcValue> {
    try {
      return await this.call(method, params, bearer);
    } catch (error) {
      if (error instanceof SdkError && error.code === -32601) {
        throw new SdkError('NotAvailable', `${method}: node has no agent_* surface`, -32601);
      }
      throw error;
    }
  }

  async getActivity(sessionId: string, address: string): Promise<AgentActivityItem[]> {
    const value = await this.agentCall('agent_getActivity', [
      { session_id: sessionId, agent_address: address },
    ]);
    if (!Array.isArray(value)) {
      throw new SdkError('InvalidResponse', 'activity is not an array');
    }
    return value as AgentActivityItem[];
  }

  /** BF-S4-P05: one outer signature for N entries via `agent_signAndSubmitBatch`.
   * Requires a live node with `[rpc] agent_signer = "node_seed"` and a deployed
   * BatchExecutor; otherwise `agentCall` maps -32601 to typed NotAvailable. */
  async signAndSubmitBatch(
    request: JsonRpcValue,
    bearer?: string,
  ): Promise<JsonRpcValue> {
    return this.agentCall('agent_signAndSubmitBatch', [request], bearer);
  }
}

export type { AgentBalance };
