import { describe, expect, it } from 'vitest';
import { catalog } from '../src/catalog';
import { sseSnippet } from '../src/pages/McpCatalog';

describe('generated MCP catalogue (sdk/catalog/catalog.json)', () => {
  it('matches the authoritative 11 tools / 7 resources registry', () => {
    expect(catalog.version).toBe(1);
    expect(catalog.source).toBe('crates/strangecoin-mcp');
    expect(catalog.tools.map((tool) => tool.name)).toEqual([
      'get_block',
      'get_balance',
      'get_nonce',
      'submit_tx',
      'call_contract',
      'estimate_fee',
      'subscribe_events',
      'fee_history',
      'get_userop_status',
      'paymaster_quote',
      'submit_userop',
    ]);
    expect(catalog.resources).toHaveLength(7);
  });

  it('marks submit_tx and submit_userop as session-bound write tools', () => {
    for (const name of ['submit_tx', 'submit_userop']) {
      const submit = catalog.tools.find((tool) => tool.name === name)!;
      expect(JSON.stringify(submit.inputSchema), `${name} schema`).toContain('session_token');
    }
  });

  it('builds the SSE snippet only from runtime config', () => {
    expect(sseSnippet(null)).toBe('');
    const snippet = sseSnippet('http://mcp.example/mcp');
    expect(snippet).toContain('"url": "http://mcp.example/mcp"');
    expect(snippet).not.toContain('127.0.0.1');
  });
});
