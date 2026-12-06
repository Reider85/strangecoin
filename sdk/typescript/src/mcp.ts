import { canonicalJson, SdkError, type JsonRpcResponse, type Transport, unwrap } from './rpc.js';
import {
  MCP_RESOURCE_URIS,
  MCP_TOOL_NAMES,
  type McpToolName,
} from './generated/mcp_catalog.js';

/**
 * Thin MCP HTTP client (ADR-0029). The node's HTTP+SSE transport is
 * Noise-XX encrypted; a pure TypeScript client cannot open that socket, so
 * callers inject a `Transport` supplied by their runtime. Without one the
 * client fails closed instead of sending plaintext to an authenticated endpoint.
 *
 * AI-P09: typed tool/resource helpers use names from the generated catalog;
 * the `strangecoin-mcp` registry is the single source of truth.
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

  async tool(name: McpToolName, args: Record<string, unknown>): Promise<unknown> {
    const result = (await this.call('tools/call', {
      name,
      arguments: args,
    })) as { content: Array<{ text: string }>; isError?: boolean };
    if (result.isError) {
      throw new SdkError('Mcp', result.content[0]?.text ?? 'tool failed');
    }
    return JSON.parse(result.content[0].text);
  }

  async toolGetBlock(height?: number, hash?: string): Promise<unknown> {
    if ((height === undefined) === (hash === undefined)) {
      throw new SdkError('Mcp', 'get_block needs exactly one of height/hash');
    }
    return this.tool(MCP_TOOL_NAMES[0], height === undefined ? { hash } : { height });
  }

  async toolGetBalance(address: string): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[1], { address });
  }

  async toolGetNonce(address: string): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[2], { address });
  }

  async toolSubmitTx(signedTxBytes: string, sessionToken: string): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[3], { signed_tx_bytes: signedTxBytes, session_token: sessionToken });
  }

  async toolCallContract(
    address: string,
    method: string,
    args: unknown[],
    calldata?: string,
  ): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[4], { address, method, args, ...(calldata ? { calldata } : {}) });
  }

  async toolEstimateFee(tx: Record<string, unknown>): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[5], { tx });
  }

  async toolSubscribeEvents(
    filter: Record<string, unknown>,
    fromHeight: number,
    cursor?: number,
    limit?: number,
  ): Promise<unknown> {
    return this.tool(MCP_TOOL_NAMES[6], {
      filter,
      from_height: fromHeight,
      ...(cursor === undefined ? {} : { cursor }),
      ...(limit === undefined ? {} : { limit }),
    });
  }

  private async readResource(uri: string): Promise<unknown> {
    const result = (await this.call('resources/read', { uri })) as {
      contents: Array<{ text: string }>;
    };
    return JSON.parse(result.contents[0].text);
  }

  async resourceTip(): Promise<unknown> {
    return this.readResource(MCP_RESOURCE_URIS[0]);
  }

  async resourceBlock(id: string): Promise<unknown> {
    return this.readResource(MCP_RESOURCE_URIS[1].replace('{height_or_hash}', id));
  }

  async resourceTx(txid: string): Promise<unknown> {
    return this.readResource(MCP_RESOURCE_URIS[2].replace('{txid}', txid));
  }

  async resourceContract(address: string): Promise<unknown> {
    return this.readResource(MCP_RESOURCE_URIS[3].replace('{address}', address));
  }

  /** Canonical payload bytes an MCP response signature covers (debug helper). */
  static signingPayload(result: unknown): string {
    return canonicalJson(result);
  }
}
