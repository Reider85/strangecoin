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

  assert.equal(MCP_TOOL_NAMES.length, 7);
  assert.equal(MCP_RESOURCE_URIS.length, 4);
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

  console.log('typescript sdk: deterministic smoke OK');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
