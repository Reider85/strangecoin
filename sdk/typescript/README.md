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
canonical message shapes; relay/signing returns `AcpRelayUnavailable` until
`agent_acpSend` lands in AI-P09. Sponsored tx is a Stage 5 stub (ADR-0032).

`npm test` builds with `tsc` and runs deterministic `node:test` assertions — no
live node, no network, no clock.
