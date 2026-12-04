// AI-P05 cookbook (a): single-agent on-chain read over JSON-RPC.
// Run from sdk/typescript after `npm install`: node ../../examples/agent_cookbook/typescript/dist/single_agent_on_chain_read.js
// (or include this file in the package tsconfig).
import { RpcClient, httpTransport } from '../../../sdk/typescript/src/index.js';

async function main(): Promise<void> {
  const rpc = new RpcClient(httpTransport('http://127.0.0.1:8545/rpc'));
  console.log('chain:', (await rpc.chainId()).toString());
  console.log('tip:', (await rpc.blockNumber()).toString());
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
