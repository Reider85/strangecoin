# @strangecoin/sdk (TypeScript)

Agent SDK for Strangecoin (AI-P05). Install with `npm install` — no Rust
toolchain, no codegen step: the `src/generated/types.ts` bindings are committed
and regenerated from Rust with `ts-rs` by maintainers.

```ts
import { RpcClient, httpTransport } from '@strangecoin/sdk';

const rpc = new RpcClient(httpTransport('http://127.0.0.1:8545/rpc'));
console.log((await rpc.chainId()).toString());
```

`McpHttpClient` needs a Noise-capable transport injected by the agent runtime
(pure TypeScript cannot open the node's Noise-XX socket). `AcpClient` produces
canonical message shapes; relaying without an injected RPC/session fails closed
with `AcpRelayUnavailable` (AI-P09). Since S5-core-P06 / ADR-0032 the
`RpcClient` sponsor helpers (`sponsorTx`, `sponsorTransaction`,
`getSponsorships`, `revokeSponsorship`) call the live `agent_*` surface: the
node returns `{user_op_hash, sponsorship_id, status}`, `-32020/-32021/-32022`
are typed paymaster errors, and a genuine `-32601` stays `NotAvailable`.

`npm test` builds with `tsc` and runs deterministic `node:test` assertions — no
live node, no network, no clock.
