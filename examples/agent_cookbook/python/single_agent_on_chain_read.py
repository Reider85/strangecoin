"""AI-P05 cookbook (a): single-agent on-chain read (LangChain tool wrapper).

STRANGECOIN_AGENT_RPC_URL overrides the default devnet URL so BF-S4-P07's CI
smoke can run this exact script against an in-process node.
"""

import os

from strangecoin_sdk.frameworks import langchain_tools
from strangecoin_sdk.rpc import RpcClient, SdkError, http_transport

rpc = RpcClient(http_transport(os.environ.get("STRANGECOIN_AGENT_RPC_URL", "http://127.0.0.1:8545/rpc")))
print("chain:", rpc.chain_id())
print("tip:", rpc.block_number())

try:
    tools = langchain_tools(rpc)
    print("langchain tools:", sorted(tools))
except SdkError as error:
    print("honest framework status:", error.kind, error)
