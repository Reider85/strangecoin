# Strangecoin Agent Console

Web console over **real** indexer/GraphQL and `agent_*` RPC data (S4-ui-P02,
`docs/spec/agent_console.md`). No mock rows exist in production mode.

## Requirements

- Node 22.23.5 / npm 10.9.9 (same pins as `tools/explorer/web/`).
- Node is not on the developer host PATH; npm evidence is produced in CI
  (`agent-console-web` job) unless a portable toolchain is available locally.

## Run

```powershell
cd tools\agent-console
npm ci
npm run dev
```

Open `http://127.0.0.1:5173/#/`. Runtime endpoints come from
`public/agent-console-config.json` (or `VITE_GRAPHQL_URL`, `VITE_AGENT_RPC_URL`,
`VITE_EXPLORER_API_URL`, `VITE_MCP_HTTP_URL` at build time). `null` means
"not configured" and the UI shows an honest unavailable marker.

All backends bind loopback by default. For browser access put `/graphql` (8550),
`/rpc` (agent server, 9002) and `/api` (explorer, 8547) behind one reverse
proxy; Vite's dev proxy already does this for local development.

## Checks

```powershell
python tools\web-kit\gen_tokens.py --check
npm run build
npm test
npm run axe
```

The axe gate disables `color-contrast` in jsdom (no layout engine); the Python
token check verifies contrast for light/dark themes. Fixtures in `tests/` are
recorded responses from `tests/agent_console_e2e.rs`, never invented data.

## Safety

The playground signs a session challenge in memory with an RFC 6979
secp256k1 signature (`@noble/curves`) and builds the matching bearer token
(`@noble/hashes/blake3`). Secrets and tokens are never written to config,
localStorage or logs. Write methods require an explicitly pasted session token
and a warning confirmation. Since S5-core-P06 / ADR-0032 the sponsor methods
(`agent_sponsorTx`, `agent_sponsorTransaction`, `agent_getSponsorships`,
`agent_revokeSponsorship`) run through the real client in the same write flow;
a node without the live surface still answers typed `-32601` (surfaced as
`NotAvailable`), and `-32020/-32021/-32022` are typed paymaster errors. The
`playground.notImplemented` catalogue key is retained for genuinely
unimplemented methods only. Full AA/fee UX closeout stays with S5-ui-P02.
