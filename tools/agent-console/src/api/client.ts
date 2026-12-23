//! Real-data API client: GraphQL (indexer) + JSON-RPC (agent server).
//! No fallback fixtures exist here — an unconfigured listener yields a typed
//! failure that the UI renders as `Unavailable` (docs/spec/agent_console.md).

import type { ConsoleConfig } from '../config';
import type { ActivityFilter, ActivityRow, LifecycleFilter, LifecycleRow } from '../types';

export class ApiFailure extends Error {
  constructor(
    public readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiFailure';
  }
}

type Json = Record<string, unknown>;

function gqlValue(value: string | number | undefined | null): string {
  if (value === undefined || value === null) return 'null';
  if (typeof value === 'number') return Number.isFinite(value) ? String(value) : 'null';
  return JSON.stringify(value);
}

function gqlArgs(values: Record<string, string | number | undefined | null>): string {
  return Object.entries(values)
    .map(([key, value]) => `${key}: ${gqlValue(value)}`)
    .join(', ');
}

export interface ConsoleApi {
  activities(filter: ActivityFilter): Promise<ActivityRow[]>;
  lifecycles(filter: LifecycleFilter): Promise<LifecycleRow[]>;
  agentCall(method: string, params?: Json, bearer?: string | null): Promise<unknown>;
  /** S5-ui-P02: catalog-driven MCP `tools/call` (write tools require a session token). */
  mcpToolCall(name: string, args?: Json, sessionToken?: string | null): Promise<unknown>;
  subscribe(
    query: string,
    onData: (data: Json) => void,
    onError?: (code: string, message: string) => void,
  ): () => void;
  explorerTxUrl(txid: string): string | null;
  /** Runtime-configured MCP HTTP+SSE origin, or null (typed unavailable). */
  mcpHttpUrl(): string | null;
}

export class ConsoleClient implements ConsoleApi {
  constructor(
    private readonly config: ConsoleConfig,
    // `fetch` must be bound: an unbound reference called as this.fetchImpl()
    // throws "Illegal invocation" in a real browser (BF-S4-P06 e2e).
    private readonly fetchImpl: typeof fetch = globalThis.fetch.bind(globalThis),
    private readonly wsImpl?: typeof WebSocket,
  ) {}

  private graphqlUrl(): string {
    if (!this.config.graphqlUrl) throw new ApiFailure('graphql_unavailable', 'GraphQL URL not configured');
    return this.config.graphqlUrl;
  }

  private async graphql<T>(query: string): Promise<T> {
    const response = await this.fetchImpl(this.graphqlUrl(), {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ query }),
    });
    if (!response.ok) throw new ApiFailure('graphql_http', `GraphQL HTTP ${response.status}`);
    const payload = (await response.json()) as { data?: T; errors?: { message: string }[] };
    if (payload.errors?.length) {
      throw new ApiFailure('graphql_error', payload.errors.map((err) => err.message).join('; '));
    }
    if (!payload.data) throw new ApiFailure('graphql_empty', 'GraphQL response has no data');
    return payload.data;
  }

  async activities(filter: ActivityFilter = {}): Promise<ActivityRow[]> {
    const args = gqlArgs({
      agentId: filter.agentId,
      counterparty: filter.counterparty,
      kind: filter.kind,
      fromHeight: filter.fromHeight,
      toHeight: filter.toHeight,
      limit: filter.limit ?? 100,
    });
    const data = await this.graphql<{ agentActivity: ActivityRow[] }>(
      `{ agentActivity(${args}) { id height seq kind agentId counterparty txid escrowTxid details } }`,
    );
    return data.agentActivity;
  }

  async lifecycles(filter: LifecycleFilter = {}): Promise<LifecycleRow[]> {
    const args = gqlArgs({
      agentId: filter.agentId,
      escrowTxid: filter.escrowTxid,
      state: filter.state,
      fromHeight: filter.fromHeight,
      toHeight: filter.toHeight,
      limit: filter.limit ?? 100,
    });
    const data = await this.graphql<{ escrowLifecycle: LifecycleRow[] }>(
      `{ escrowLifecycle(${args}) { agentA agentB taskHash state escrowTxid idBytes deadlineBlock createdHeight updatedHeight } }`,
    );
    return data.escrowLifecycle;
  }

  async agentCall(method: string, params: Json = {}, bearer?: string | null): Promise<unknown> {
    if (!this.config.agentRpcUrl) throw new ApiFailure('agent_rpc_unavailable', 'Agent RPC URL not configured');
    const headers: Record<string, string> = { 'content-type': 'application/json' };
    if (bearer) headers.authorization = `Bearer ${bearer}`;
    const response = await this.fetchImpl(this.config.agentRpcUrl, {
      method: 'POST',
      headers,
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    const payload = (await response.json()) as { result?: unknown; error?: { code: number; message: string } };
    if (payload.error) throw new ApiFailure(`rpc_${payload.error.code}`, payload.error.message);
    return payload.result;
  }

  async mcpToolCall(
    name: string,
    args: Json = {},
    sessionToken?: string | null,
  ): Promise<unknown> {
    const url = this.mcpHttpUrl();
    if (!url) throw new ApiFailure('mcp_unavailable', 'MCP HTTP URL not configured');
    const headers: Record<string, string> = { 'content-type': 'application/json' };
    if (sessionToken) headers.authorization = `Bearer ${sessionToken}`;
    const argumentsWithSession = sessionToken
      ? { ...args, session_token: sessionToken }
      : args;
    const response = await this.fetchImpl(url, {
      method: 'POST',
      headers,
      body: JSON.stringify({
        jsonrpc: '2.0',
        id: 1,
        method: 'tools/call',
        params: { name, arguments: argumentsWithSession },
      }),
    });
    if (!response.ok) throw new ApiFailure('mcp_http', `MCP HTTP ${response.status}`);
    const payload = (await response.json()) as { result?: unknown; error?: { code: number; message: string } };
    if (payload.error) throw new ApiFailure(`mcp_${payload.error.code}`, payload.error.message);
    return payload.result;
  }

  subscribe(
    query: string,
    onData: (data: Json) => void,
    onError?: (code: string, message: string) => void,
  ): () => void {
    let url: URL;
    try {
      url = new URL(this.graphqlUrl());
    } catch (err) {
      onError?.('graphql_unavailable', String(err));
      return () => {};
    }
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.pathname = url.pathname.replace(/\/$/, '') + '/ws';
    const WebSocketImpl = this.wsImpl ?? WebSocket;
    if (!WebSocketImpl) {
      onError?.('websocket_unavailable', 'WebSocket is unavailable');
      return () => {};
    }
    const socket = new WebSocketImpl(url.toString());
    let acknowledged = false;
    socket.onopen = () => {
      socket.send(JSON.stringify({ type: 'connection_init', payload: {} }));
    };
    socket.onmessage = (event: MessageEvent<string>) => {
      let message: { type?: string; payload?: { data?: Json }; id?: string };
      try {
        message = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (message.type === 'connection_ack' && !acknowledged) {
        acknowledged = true;
        socket.send(JSON.stringify({ id: '1', type: 'subscribe', payload: { query } }));
      } else if (message.type === 'next' && message.payload?.data) {
        onData(message.payload.data);
      } else if (message.type === 'error') {
        onError?.('graphql_subscription', JSON.stringify(message.payload ?? {}));
      }
    };
    socket.onerror = () => onError?.('graphql_ws', 'subscription socket error');
    return () => socket.close();
  }

  explorerTxUrl(txid: string): string | null {
    if (!this.config.explorerApiBaseUrl) return null;
    const base = this.config.explorerApiBaseUrl.replace(/\/$/, '');
    return `${base}/api/v1/txs/${encodeURIComponent(txid)}`;
  }

  mcpHttpUrl(): string | null {
    return this.config.mcpHttpUrl;
  }
}
