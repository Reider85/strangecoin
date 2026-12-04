import { canonicalJson, SdkError, type JsonRpcResponse, type Transport, unwrap } from './rpc.js';
import type { AgentBalance } from './generated/types.js';

/**
 * Thin MCP HTTP client (ADR-0029). The node's HTTP+SSE transport is
 * Noise-XX encrypted; a pure TypeScript client cannot open that socket, so
 * callers inject a `Transport` supplied by their runtime (node relay or a
 * WASM Noise implementation). Without one the client fails closed instead of
 * sending plaintext to an authenticated endpoint.
 */
export class McpHttpClient {
  constructor(private readonly transport: Transport | null = null) {}

  private requireTransport(): Transport {
    if (!this.transport) {
      throw new SdkError(
        'Mcp',
        'Noise-XX transport unavailable: inject a node-relayed or WASM transport',
      );
    }
    return this.transport;
  }

  async call(method: string, params: object = {}): Promise<unknown> {
    const response: JsonRpcResponse = await this.requireTransport().post(method, params, 1);
    return unwrap(response);
  }

  async tools(): Promise<string[]> {
    const result = (await this.call('tools/list')) as { tools: Array<{ name: string }> };
    return result.tools.map((tool) => tool.name);
  }

  async getBalance(address: string): Promise<AgentBalance> {
    const result = (await this.call('tools/call', {
      name: 'get_balance',
      arguments: { address },
    })) as { content: Array<{ text: string }>; isError?: boolean };
    if (result.isError) {
      throw new SdkError('Mcp', result.content[0]?.text ?? 'tool failed');
    }
    return JSON.parse(result.content[0].text) as AgentBalance;
  }

  /** Canonical payload bytes an MCP response signature covers (debug helper). */
  static signingPayload(result: unknown): string {
    return canonicalJson(result);
  }
}
