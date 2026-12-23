import { describe, expect, it } from 'vitest';
import { ApiFailure, ConsoleClient } from '../src/api/client';
import type { ConsoleConfig } from '../src/config';
import { fixture, graphqlResponse, rpcResponse } from './fixtures';

const config: ConsoleConfig = {
  graphqlUrl: 'http://127.0.0.1:8550/graphql',
  agentRpcUrl: 'http://127.0.0.1:9002/rpc',
  explorerApiBaseUrl: 'http://127.0.0.1:8547',
  mcpHttpUrl: null,
};

function fetcher(payload: (url: string, init?: RequestInit) => unknown): typeof fetch {
  return (async (input: string | URL | Request, init?: RequestInit) => {
    const url = String(input);
    return new Response(JSON.stringify(payload(url, init)), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  }) as typeof fetch;
}

class FakeSocket {
  static sent: string[] = [];
  static closed = false;
  static instance: FakeSocket | null = null;
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor(public readonly url: string) {
    FakeSocket.instance = this;
  }
  send(text: string) {
    FakeSocket.sent.push(text);
    if (text.includes('connection_init')) this.onmessage?.({ data: JSON.stringify({ type: 'connection_ack' }) });
  }
  close() {
    FakeSocket.closed = true;
  }
}

describe('agent console API client', () => {
  it('sends real GraphQL filters and decodes recorded activity rows', async () => {
    let query = '';
    const client = new ConsoleClient(
      config,
      fetcher((_url, init) => {
        const body = JSON.parse(String(init?.body)) as { query: string };
        query = body.query;
        return graphqlResponse(body.query);
      }),
    );
    const rows = await client.activities({ agentId: 'aa', kind: 'acp_task', fromHeight: 3, toHeight: 9 });
    expect(rows).toEqual(fixture.activities);
    expect(query).toContain('agentId: "aa"');
    expect(query).toContain('kind: "acp_task"');
    expect(query).toContain('fromHeight: 3');
    expect(query).toContain('toHeight: 9');
  });

  it('surfaces typed GraphQL and RPC errors', async () => {
    const client = new ConsoleClient(config, fetcher(() => ({ errors: [{ message: 'bad query' }] })));
    await expect(client.activities()).rejects.toMatchObject({ code: 'graphql_error' });

    const rpc = new ConsoleClient(config, fetcher(() => ({ error: { code: -32048, message: 'session required' } })));
    await expect(rpc.agentCall('agent_getBalance')).rejects.toMatchObject({ code: 'rpc_-32048' });
  });

  it('passes the bearer token and returns only the JSON-RPC result', async () => {
    let authorization: string | undefined;
    const client = new ConsoleClient(
      config,
      fetcher((_url, init) => {
        const headers = init?.headers as Record<string, string>;
        authorization = headers.authorization;
        const body = JSON.parse(String(init?.body)) as { method: string; params: unknown };
        return { result: rpcResponse(body.method, body.params) };
      }),
    );
    const result = await client.agentCall('agent_getSessionInfo', {}, 'token-json');
    expect(authorization).toBe('Bearer token-json');
    expect(result).toMatchObject({ session_id: 'agent_vector' });
  });

  it('calls catalog-driven MCP submit_userop with an explicit session token', async () => {
    let body: Record<string, unknown> | null = null;
    let authorization: string | undefined;
    const client = new ConsoleClient(
      { ...config, mcpHttpUrl: 'http://127.0.0.1:9003/mcp' },
      fetcher((_url, init) => {
        authorization = (init?.headers as Record<string, string>).authorization;
        body = JSON.parse(String(init?.body)) as Record<string, unknown>;
        return { result: { status: 'pooled' } };
      }),
    );
    const result = await client.mcpToolCall('submit_userop', { user_op: {} }, 'session-token');
    expect(result).toEqual({ status: 'pooled' });
    expect(authorization).toBe('Bearer session-token');
    expect(body).toMatchObject({
      method: 'tools/call',
      params: { name: 'submit_userop', arguments: { session_token: 'session-token' } },
    });
  });

  it('fails closed when no listener is configured', async () => {
    const empty: ConsoleConfig = {
      graphqlUrl: null,
      agentRpcUrl: null,
      explorerApiBaseUrl: null,
      mcpHttpUrl: null,
    };
    const client = new ConsoleClient(empty, fetcher(() => ({})));
    await expect(client.activities()).rejects.toBeInstanceOf(ApiFailure);
    await expect(client.agentCall('agent_getBalance')).rejects.toBeInstanceOf(ApiFailure);
    await expect(client.mcpToolCall('submit_userop', {}, 'session')).rejects.toMatchObject({
      code: 'mcp_unavailable',
    });
    expect(client.explorerTxUrl('abcd')).toBeNull();
  });

  it('speaks graphql-transport-ws during subscription handshake', () => {
    FakeSocket.sent = [];
    FakeSocket.closed = false;
    const client = new ConsoleClient(config, fetcher(() => ({})), FakeSocket as unknown as typeof WebSocket);
    const frames: unknown[] = [];
    const stop = client.subscribe('subscription { agentActivity { id } }', (data) => frames.push(data));
    const socket = FakeSocket.instance!;
    expect(socket.url).toBe('ws://127.0.0.1:8550/graphql/ws');
    socket.onopen?.();
    expect(FakeSocket.sent[0]).toContain('connection_init');
    expect(FakeSocket.sent[1]).toContain('subscribe');
    socket.onmessage?.({ data: JSON.stringify({ type: 'next', payload: { data: { agentActivity: [] } } }) });
    expect(frames).toEqual([{ agentActivity: [] }]);
    stop();
    expect(FakeSocket.closed).toBe(true);
  });
});
