"""Typed MCP helper for Python agents (ADR-0029, AI-P09 catalog codegen).

Noise-XX is not implemented in pure Python here: callers inject a transport
from their runtime. Absent one, methods raise a typed error — never plaintext
to an authenticated endpoint.
"""

from typing import Any, Dict, Optional

from .generated.mcp_catalog import MCP_RESOURCE_URIS, MCP_TOOL_NAMES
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

    def tool(self, name: str, args: Dict[str, Any]) -> Any:
        result = self.call("tools/call", {"name": name, "arguments": args})
        if result.get("isError"):
            raise SdkError("Mcp", result["content"][0]["text"])
        return result["content"][0]["text"]

    def tool_get_block(self, height: Optional[int] = None, hash: Optional[str] = None) -> Any:
        if (height is None) == (hash is None):
            raise SdkError("Mcp", "get_block needs exactly one of height/hash")
        return self.tool(MCP_TOOL_NAMES[0], {"height": height} if height is not None else {"hash": hash})

    def tool_get_balance(self, address: str) -> Any:
        return self.tool(MCP_TOOL_NAMES[1], {"address": address})

    def tool_get_nonce(self, address: str) -> Any:
        return self.tool(MCP_TOOL_NAMES[2], {"address": address})

    def tool_submit_tx(self, signed_tx_bytes: str, session_token: str) -> Any:
        return self.tool(
            MCP_TOOL_NAMES[3],
            {"signed_tx_bytes": signed_tx_bytes, "session_token": session_token},
        )

    def tool_call_contract(
        self, address: str, method: str, args: list, calldata: Optional[str] = None
    ) -> Any:
        params: Dict[str, Any] = {"address": address, "method": method, "args": args}
        if calldata is not None:
            params["calldata"] = calldata
        return self.tool(MCP_TOOL_NAMES[4], params)

    def tool_estimate_fee(self, tx: Dict[str, Any]) -> Any:
        return self.tool(MCP_TOOL_NAMES[5], {"tx": tx})

    def tool_subscribe_events(
        self,
        filter: Dict[str, Any],
        from_height: int,
        cursor: Optional[int] = None,
        limit: Optional[int] = None,
    ) -> Any:
        params: Dict[str, Any] = {"filter": filter, "from_height": from_height}
        if cursor is not None:
            params["cursor"] = cursor
        if limit is not None:
            params["limit"] = limit
        return self.tool(MCP_TOOL_NAMES[6], params)

    def _read_resource(self, uri: str) -> Any:
        result = self.call("resources/read", {"uri": uri})
        return result["contents"][0]["text"]

    def resource_tip(self) -> Any:
        return self._read_resource(MCP_RESOURCE_URIS[0])

    def resource_block(self, id: str) -> Any:
        return self._read_resource(MCP_RESOURCE_URIS[1].replace("{height_or_hash}", id))

    def resource_tx(self, txid: str) -> Any:
        return self._read_resource(MCP_RESOURCE_URIS[2].replace("{txid}", txid))

    def resource_contract(self, address: str) -> Any:
        return self._read_resource(MCP_RESOURCE_URIS[3].replace("{address}", address))

    @staticmethod
    def signing_payload(result: Any) -> str:
        return canonical_json(result)
