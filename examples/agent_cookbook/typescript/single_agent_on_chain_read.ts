// AI-P05 cookbook (a): single-agent on-chain read over JSON-RPC.
// Run from sdk/typescript after `npm test` (builds dist):
//   STRANGECOIN_AGENT_RPC_URL=http://127.0.0.1:PORT/rpc \
//     node --experimental-strip-types ../../examples/agent_cookbook/typescript/single_agent_on_chain_read.ts
// The env override lets BF-S4-P07's CI smoke run this exact script against an
// in-process node; without it the local devnet URL is used.
import { RpcClient, httpTransport } from '../../../sdk/typescript/dist/index.js';

async function main(): Promise<void> {
  const url = process.env.STRANGECOIN_AGENT_RPC_URL ?? 'http://127.0.0.1:8545/rpc';
  const rpc = new RpcClient(httpTransport(url));
  console.log('chain:', (await rpc.chainId()).toString());
  console.log('tip:', (await rpc.blockNumber()).toString());
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
