"""AI-P09 cookbook (b) dev-only mock smoke: LangChain tool wrapper.

Deterministic transport — no network, no wall clock, no keys. BF-S4-P07 moved
CI coverage to the real live-node examples (`tests/cookbook_live_smoke.rs`);
this file stays as a local, dependency-free helper.
Run: PYTHONPATH=sdk/python python examples/agent_cookbook/python/cookbook_b_smoke.py
"""

from strangecoin_sdk.frameworks import langchain_tools
from strangecoin_sdk.rpc import RpcClient, SdkError


def mock_transport(method, params, request_id, bearer=None):
    values = {"eth_chainId": "0x3", "eth_getBalance": "0x64"}
    return {"jsonrpc": "2.0", "id": request_id, "result": values.get(method)}


def main():
    rpc = RpcClient(mock_transport)
    assert rpc.chain_id() == 3
    assert rpc.get_balance("rsc1devnet") == 100
    try:
        tools = langchain_tools(rpc)
    except SdkError as error:
        print("honest framework status:", error.kind)
    else:
        print("langchain tools:", sorted(tools))


if __name__ == "__main__":
    main()
