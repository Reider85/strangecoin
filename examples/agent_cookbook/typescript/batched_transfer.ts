// BF-S4-P05 cookbook (b′): single-signer batch of three transfers.
// Env-gated: talks to a real agent_* listener. Set
// STRANGECOIN_AGENT_RPC_URL (e.g. http://127.0.0.1:9002),
// STRANGECOIN_AGENT_SESSION_TOKEN (an opened agent session) and
// STRANGECOIN_BATCH_RECIPIENTS (three comma-separated addresses). The node must
// run with `[rpc] agent_enabled`, `[rpc] agent_signer = "node_seed"` and a
// deployed BatchExecutor; otherwise the helper fails closed. Not run in
// default CI — the deterministic CI smoke lives in sdk/typescript/tests/run.ts.
import { RpcClient, SdkError, httpTransport } from '../../../sdk/typescript/src/index.js';

async function main(): Promise<void> {
  const url = process.env.STRANGECOIN_AGENT_RPC_URL;
  const token = process.env.STRANGECOIN_AGENT_SESSION_TOKEN;
  const recipients = (process.env.STRANGECOIN_BATCH_RECIPIENTS ?? '')
    .split(',')
    .map((value) => value.trim())
    .filter(Boolean);

  if (!url || !token || recipients.length !== 3) {
    throw new Error(
      'env-gated example: set STRANGECOIN_AGENT_RPC_URL, ' +
        'STRANGECOIN_AGENT_SESSION_TOKEN and 3 comma-separated ' +
        'STRANGECOIN_BATCH_RECIPIENTS (live node with node_seed signer)',
    );
  }

  const rpc = new RpcClient(httpTransport(url));
  const values = [7, 11, 13];
  const transactions = recipients.map((to, index) => ({
    sender: 'ignored-by-server',
    receiver: to,
    to,
    amount: values[index],
    value: values[index],
    nonce: index,
    chain_id: 3,
    fee: 0,
    signature: [],
  }));

  try {
    const result = await rpc.signAndSubmitBatch(
      { batch_id: 'cookbook-b-prime', transactions },
      token,
    );
    console.log('batch:', result);
  } catch (error) {
    if (error instanceof SdkError) {
      console.log('honest failure:', error.kind, error.message);
      return;
    }
    throw error;
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
