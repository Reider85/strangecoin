// AI-P05 cookbook (b): ACP task chain. Signing/delivery happen in the agent's
// own node; this TypeScript example shows the canonical message shape and the
// typed relay failure until AI-P09 adds `agent_acpSend`.
import { AcpClient } from '../../../sdk/typescript/src/index.js';

async function main(): Promise<void> {
  const a = new AcpClient('02' + 'a1'.repeat(32));
  const b = new AcpClient('02' + 'b2'.repeat(32));
  const message = AcpClient.negotiateMessage(a.agentIdHex(), b.agentIdHex(), 1, {
    task: 'summarize document X',
  });
  console.log('canonical signing bytes:', AcpClient.signingBytes(message, a.agentIdHex()));
  try {
    await a.relaySend(new TextEncoder().encode(JSON.stringify(message)));
  } catch (error) {
    console.log('honest relay status:', (error as Error).message);
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
