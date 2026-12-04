import assert from 'node:assert/strict';
import {
  AcpClient,
  canonicalJson,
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
    const result: Record<string, unknown> = {};
    if (method === 'eth_chainId') result.result = '0x3';
    if (method === 'eth_getBalance') result.result = '0x64';
    return { jsonrpc: '2.0', id, result } as JsonRpcResponse;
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

  console.log('typescript sdk: deterministic smoke OK');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
