"""ACP helpers for Python agents (single source of truth: ADR-0030).

Direct P2P Noise is unavailable in a browser/Python process; the
`agent_acpSend` node relay arrives in AI-P09. `relay_send` therefore fails
closed with `SdkError(kind="AcpRelayUnavailable")`.
"""

from typing import Any, Dict, Optional

from .rpc import SdkError, canonical_json


class AcpClient:
    def __init__(self, agent_id: str):
        self.agent_id = agent_id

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

    def relay_send(self, _frame: bytes) -> None:
        raise SdkError("AcpRelayUnavailable", "agent_acpSend node RPC arrives in AI-P09")

    @staticmethod
    def sponsored_tx() -> None:
        """Paymaster support is Stage 5 (ADR-0032) — honest stub."""
        raise SdkError("NotAvailable", "agent_sponsorTx: Stage 5 paymaster (ADR-0032)")
