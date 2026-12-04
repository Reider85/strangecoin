"""MCP helper for Python agents (ADR-0029).

Noise-XX is not implemented in pure Python here: callers inject a transport
from their runtime. Absent one, methods raise a typed error — never plaintext
to an authenticated endpoint.
"""

from typing import Any, Callable, Dict, Optional

from .rpc import SdkError, Transport, canonical_json, unwrap


class McpHttpClient:
    def __init__(self, transport: Optional[Transport] = None):
        self._transport = transport

    def _require(self) -> Transport:
        if self._transport is None:
            raise SdkError(
                "Mcp", "Noise-XX transport unavailable: inject node-relayed transport"
            )
        return self._transport

    def call(self, method: str, params: Optional[Dict[str, Any]] = None) -> Any:
        response: Dict[str, Any] = self._require()(method, [params or {}], 1)
        return unwrap(response)

    def tools(self) -> list:
        result = self.call("tools/list")
        return [tool["name"] for tool in result["tools"]]

    def get_balance(self, address: str) -> Dict[str, Any]:
        result = self.call(
            "tools/call", {"name": "get_balance", "arguments": {"address": address}}
        )
        if result.get("isError"):
            raise SdkError("Mcp", result["content"][0]["text"])
        return result["content"][0]["text"]

    @staticmethod
    def signing_payload(result: Any) -> str:
        return canonical_json(result)

