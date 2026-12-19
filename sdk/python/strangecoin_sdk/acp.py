"""ACP helpers for Python agents (single source of truth: ADR-0030).

Direct P2P Noise is unavailable in a browser/Python process; signed frames
are relayed through `agent_acpSend` on the agent's trusted local node. Without
an injected RPC client and session token, `relay_send` fails closed with
`SdkError(kind="AcpRelayUnavailable")`.
"""

from typing import Any, Dict, Optional

from .rpc import RpcClient, SdkError, canonical_json


class AcpClient:
    def __init__(
        self,
        agent_id: str,
        rpc: Optional[RpcClient] = None,
        session_token: Optional[str] = None,
    ):
        self.agent_id = agent_id
        self.rpc = rpc
        self.session_token = session_token

    @staticmethod
    def negotiate_message(agent_a: str, agent_b: str, nonce: int, task_spec: Any) -> Dict[str, Any]:
        return {
            "type": "ACP_NEGOTIATE",
            "agent_id_a": agent_a,
            "agent_id_b": agent_b,
            "agent_nonce": nonce,
            "task_spec": task_spec,
        }

    @staticmethod
    def signing_bytes(message: Dict[str, Any], sender_agent_id: str) -> str:
        return canonical_json({"message": message, "sender_agent_id": sender_agent_id})

    def relay_send(self, frame: bytes) -> Any:
        if self.rpc is None or self.session_token is None:
            raise SdkError("AcpRelayUnavailable", "inject RpcClient and a session token")
        return self.rpc.agent_call("agent_acpSend", [{"frame": frame.hex()}], self.session_token)

    def sponsored_tx(
        self, request: Dict[str, Any], session_token: Optional[str] = None
    ) -> Dict[str, Any]:
        """S5-core-P06 / ADR-0032: request sponsorship through the trusted node.

        Fails closed with `AcpRelayUnavailable` when no RPC client was injected.
        """
        if self.rpc is None:
            raise SdkError("AcpRelayUnavailable", "inject RpcClient for sponsored_tx")
        token = session_token if session_token is not None else self.session_token
        return self.rpc.sponsor_tx(request, token)
