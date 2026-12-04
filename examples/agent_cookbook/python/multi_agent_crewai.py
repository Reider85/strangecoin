"""AI-P05 cookbook (c): three CrewAI-style agents coordinating over ACP.

The framework wrappers are intentionally thin: CrewAI is optional and the
SDK reports FrameworkNotInstalled rather than faking a crew. The ACP message
shapes and the relay stub are real and deterministic.
"""

from strangecoin_sdk.acp import AcpClient
from strangecoin_sdk.frameworks import crewai_tools
from strangecoin_sdk.rpc import RpcClient, SdkError, http_transport

a = AcpClient("02" + "a1" * 32)
b = AcpClient("02" + "b2" * 32)
c = AcpClient("02" + "c3" * 32)

for assigner, performer in ((a, b), (b, c)):
    message = AcpClient.negotiate_message(
        assigner.agent_id, performer.agent_id, 1, {"task": "subtask"}
    )
    print(AcpClient.signing_bytes(message, assigner.agent_id))

try:
    tools = crewai_tools(RpcClient(http_transport("http://127.0.0.1:8545/rpc")))
    print("crewai tools:", sorted(tools))
except SdkError as error:
    print("honest framework status:", error.kind, error)
