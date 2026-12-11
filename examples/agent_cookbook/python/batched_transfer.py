"""BF-S4-P05 cookbook (b′): single-signer batch of three transfers.

Env-gated: this example talks to a real agent_* listener. Set
STRANGECOIN_AGENT_RPC_URL (e.g. http://127.0.0.1:9002),
STRANGECOIN_AGENT_SESSION_TOKEN (an opened agent session) and
STRANGECOIN_BATCH_RECIPIENTS (three comma-separated addresses). The node must
run with `[rpc] agent_enabled`, `[rpc] agent_signer = "node_seed"` and a
deployed BatchExecutor; otherwise the helper fails closed. Not run in default
CI — the deterministic CI smoke lives in sdk/python/tests/test_sdk.py.
"""

import os

from strangecoin_sdk.rpc import RpcClient, SdkError, http_transport

url = os.environ.get("STRANGECOIN_AGENT_RPC_URL")
token = os.environ.get("STRANGECOIN_AGENT_SESSION_TOKEN")
recipients = [
    address.strip()
    for address in os.environ.get("STRANGECOIN_BATCH_RECIPIENTS", "").split(",")
    if address.strip()
]

if not url or not token or len(recipients) != 3:
    raise SystemExit(
        "env-gated example: set STRANGECOIN_AGENT_RPC_URL, "
        "STRANGECOIN_AGENT_SESSION_TOKEN and 3 comma-separated "
        "STRANGECOIN_BATCH_RECIPIENTS (live node with node_seed signer)"
    )

rpc = RpcClient(http_transport(url))
entries = [
    {
        "sender": "ignored-by-server",
        "receiver": to,
        "to": to,
        "amount": amount,
        "value": amount,
        "nonce": index,
        "chain_id": 3,
        "fee": 0,
        "signature": [],
    }
    for index, (to, amount) in enumerate(zip(recipients, (7, 11, 13)))
]

try:
    result = rpc.sign_and_submit_batch(
        {"batch_id": "cookbook-b-prime", "transactions": entries}, token
    )
except SdkError as error:
    print("honest failure:", error.kind, error)
else:
    print("batch:", result.get("batch_id"), result.get("status"), result.get("total_count"))
