import assert from 'node:assert/strict';
import {
  AcpClient,
  canonicalJson,
  MCP_RESOURCE_URIS,
  MCP_TOOL_NAMES,
  McpHttpClient,
  RpcClient,
  SdkError,
  type JsonRpcResponse,
  type Transport,
} from '../src/index.js';

const calls: Array<{ method: string; params: unknown; id: number }> = [];
const transport: Transport = {
  async post(method, params, id) {
    calls.push({ method, params, id });
    if (method === 'eth_chainId') return { jsonrpc: '2.0', id, result: '0x3' };
    if (method === 'eth_getBalance') return { jsonrpc: '2.0', id, result: '0x64' };
    return { jsonrpc: '2.0', id } as JsonRpcResponse;
  },
};

async function main(): Promise<void> {
  const rpc = new RpcClient(transport);
  assert.equal(await rpc.chainId(), 3n);
  assert.equal(await rpc.getBalance('rsc1x'), 100n);
  assert.deepEqual(
    calls.map((call) => call.method),
    ['eth_chainId', 'eth_getBalance'],
  );

  assert.equal(canonicalJson({ b: 1, a: { d: 2, c: 3 } }), '{"a":{"c":3,"d":2},"b":1}');

  const mcp = new McpHttpClient();
  await assert.rejects(() => mcp.tools(), (error: unknown) => {
    assert.ok(error instanceof SdkError);
    assert.equal(error.kind, 'Mcp');
    return true;
  });

  const acp = new AcpClient('02' + 'ab'.repeat(32));
  const message = AcpClient.negotiateMessage('a', 'b', 1, { task: 'read' });
  assert.equal(message.type, 'ACP_NEGOTIATE');
  assert.ok(AcpClient.signingBytes(message, 'a').startsWith('{"message":{'));
  await assert.rejects(() => acp.relaySend(new Uint8Array([1])), (error: unknown) => {
    assert.ok(error instanceof SdkError);
    assert.equal(error.kind, 'AcpRelayUnavailable');
    return true;
  });

  assert.equal(MCP_TOOL_NAMES.length, 11);
  assert.equal(MCP_RESOURCE_URIS.length, 7);
  const mcpTransport: Transport = {
    async post(method, params, id) {
      if (method === 'tools/call') {
        const call = params as { name: string; arguments: { address: string } };
        assert.equal(call.name, MCP_TOOL_NAMES[1]);
        return {
          jsonrpc: '2.0',
          id,
          result: {
            content: [{ type: 'text', text: JSON.stringify({ confirmed: '100', pending: '0' }) }],
          },
        };
      }
      return { jsonrpc: '2.0', id, result: {} };
    },
  };
  const mcpTyped = new McpHttpClient(mcpTransport);
  assert.deepEqual(await mcpTyped.toolGetBalance('rsc1x'), { confirmed: '100', pending: '0' });

  // BF-S4-P05: typed batch helper — method, params, bearer and typed -32601.
  const batchRequest = { batch_id: 'b1', transactions: [1, 2, 3] };
  let batchCall: { method: string; params: unknown; bearer?: string } | undefined;
  const batchTransport: Transport = {
    async post(method, params, id, bearer) {
      batchCall = { method, params, bearer };
      return {
        jsonrpc: '2.0',
        id,
        result: { batch_id: 'b1', total_count: 3, status: 'queued' },
      };
    },
  };
  const batchResult = await new RpcClient(batchTransport).signAndSubmitBatch(
    batchRequest,
    'session-token',
  );
  assert.deepEqual(batchResult, { batch_id: 'b1', total_count: 3, status: 'queued' });
  assert.equal(batchCall?.method, 'agent_signAndSubmitBatch');
  assert.deepEqual(batchCall?.params, [batchRequest]);
  assert.equal(batchCall?.bearer, 'session-token');

  const noAgent: Transport = {
    async post(method, _params, id) {
      assert.equal(method, 'agent_signAndSubmitBatch');
      return { jsonrpc: '2.0', id, error: { code: -32601, message: 'no agent_* server' } };
    },
  };
  await assert.rejects(
    () => new RpcClient(noAgent).signAndSubmitBatch(batchRequest),
    (error: unknown) => {
      assert.ok(error instanceof SdkError);
      assert.equal(error.kind, 'NotAvailable');
      return true;
    },
  );

  // S5-core-P06 / ADR-0032: deterministic sponsor round-trip + typed errors.
  const sponsorRequest = {
    session_id: 'session-0',
    unsigned_tx: { type: 'transfer', to: 'rsc1...', amount: '1' },
    paymaster_address: 'rsc1paymaster',
  };
  const sponsorResponse = {
    user_op_hash: `0x${'11'.repeat(32)}`,
    sponsorship_id: 'sp-1',
    status: 'sponsored',
  };
  let sponsorCall: { method: string; params: unknown; bearer?: string } | undefined;
  const sponsorTransport: Transport = {
    async post(method, params, id, bearer) {
      sponsorCall = { method, params, bearer };
      return { jsonrpc: '2.0', id, result: sponsorResponse };
    },
  };
  const sponsorRpc = new RpcClient(sponsorTransport);
  assert.deepEqual(await sponsorRpc.sponsorTx(sponsorRequest, 'session-token'), sponsorResponse);
  assert.equal(sponsorCall?.method, 'agent_sponsorTx');
  assert.deepEqual(sponsorCall?.params, [sponsorRequest]);
  assert.equal(sponsorCall?.bearer, 'session-token');
  assert.deepEqual(
    await new RpcClient(sponsorTransport).sponsorTx(sponsorRequest, 'session-token'),
    sponsorResponse,
  );

  for (const [code, kind] of [
    [-32020, 'SponsorQuotaExceeded'],
    [-32021, 'PaymasterInsolvent'],
    [-32022, 'SponsorPolicyDenied'],
  ] as const) {
    const failing: Transport = {
      async post(method, _params, id) {
        assert.equal(method, 'agent_sponsorTx');
        return { jsonrpc: '2.0', id, error: { code, message: 'denied' } };
      },
    };
    await assert.rejects(() => new RpcClient(failing).sponsorTx(sponsorRequest), (error: unknown) => {
      assert.ok(error instanceof SdkError);
      assert.equal(error.kind, kind);
      return true;
    });
  }

  console.log('typescript sdk: deterministic smoke OK');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
