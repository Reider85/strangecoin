"""JSON-RPC 2.0 client (hand-rolled, stdlib only — no requests dependency)."""

import json
import urllib.request
from typing import Any, Callable, Dict, List, Optional


class SdkError(Exception):
    """Typed failure. `kind` is stable across Rust/TS/Python SDKs."""

    def __init__(self, kind: str, message: str, code: Optional[int] = None):
        super().__init__(message)
        self.kind = kind
        self.code = code


Transport = Callable[..., Dict[str, Any]]


def http_transport(url: str, timeout: float = 10.0) -> Transport:
    """Default transport over urllib (HTTP POST)."""

    def post(
        method: str, params: List[Any], request_id: int, bearer: Optional[str] = None
    ) -> Dict[str, Any]:
        payload = json.dumps(
            {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params},
            sort_keys=True,
            separators=(",", ":"),
        ).encode("utf-8")
        headers = {"Content-Type": "application/json"}
        if bearer:
            headers["Authorization"] = f"Bearer {bearer}"
        request = urllib.request.Request(url, data=payload, headers=headers)
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.loads(response.read().decode("utf-8"))

    return post


def canonical_json(value: Any) -> str:
    """Canonical JSON: sorted keys, compact separators (ADR-0029/0030)."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def quantity(value: Any) -> int:
    if not isinstance(value, str) or not value.startswith("0x"):
        raise SdkError("InvalidResponse", "quantity has no 0x prefix")
    return int(value, 16)


def unwrap(response: Dict[str, Any]) -> Any:
    if "error" in response:
        error = response["error"]
        raise SdkError("Rpc", error.get("message", "rpc error"), error.get("code"))
    if "result" not in response:
        raise SdkError("InvalidResponse", "response has no result")
    return response["result"]


class RpcClient:
    def __init__(self, transport: Transport):
        self._transport = transport
        self._next_id = 1

    def call(
        self, method: str, params: Optional[List[Any]] = None, bearer: Optional[str] = None
    ) -> Any:
        request_id = self._next_id
        self._next_id += 1
        return unwrap(self._transport(method, params or [], request_id, bearer))

    def chain_id(self) -> int:
        return quantity(self.call("eth_chainId"))

    def block_number(self) -> int:
        return quantity(self.call("eth_blockNumber"))

    def get_balance(self, address: str, tag: str = "latest") -> int:
        return quantity(self.call("eth_getBalance", [address, tag]))

    def get_transaction_count(self, address: str, tag: str = "latest") -> int:
        return quantity(self.call("eth_getTransactionCount", [address, tag]))

    def send_raw_transaction(self, raw_hex: str) -> str:
        result = self.call("eth_sendRawTransaction", [raw_hex])
        if not isinstance(result, str):
            raise SdkError("InvalidResponse", "sendRawTransaction returned non-string")
        return result

    def agent_call(
        self, method: str, params: Optional[List[Any]] = None, bearer: Optional[str] = None
    ) -> Any:
        """agent_* methods are live on the opt-in :9002 listener since AI-P06.

        S5-core-P06 / ADR-0032: -32020/-32021/-32022 map to typed paymaster
        errors; a genuine -32601 still maps to NotAvailable (no fabrication).
        """
        try:
            return self.call(method, params, bearer)
        except SdkError as error:
            if error.code == -32601:
                raise SdkError("NotAvailable", f"{method}: node has no agent_* surface", -32601)
            if error.code == -32020:
                raise SdkError("SponsorQuotaExceeded", str(error), error.code)
            if error.code == -32021:
                raise SdkError("PaymasterInsolvent", str(error), error.code)
            if error.code == -32022:
                raise SdkError("SponsorPolicyDenied", str(error), error.code)
            raise

    def get_activity(self, session_id: str, agent_address: str) -> List[Dict[str, Any]]:
        value = self.agent_call(
            "agent_getActivity",
            [{"session_id": session_id, "agent_address": agent_address}],
        )
        if not isinstance(value, list):
            raise SdkError("InvalidResponse", "activity is not an array")
        return value

    def sign_and_submit_batch(
        self, request: Dict[str, Any], bearer: Optional[str] = None
    ) -> Dict[str, Any]:
        """BF-S4-P05: one outer signature for N entries.

        Requires a live node with `[rpc] agent_signer = "node_seed"` and a
        deployed BatchExecutor; `agent_call` maps -32601 to NotAvailable.
        """
        value = self.agent_call("agent_signAndSubmitBatch", [request], bearer)
        if not isinstance(value, dict):
            raise SdkError("InvalidResponse", "batch response is not an object")
        return value

    def sponsor_tx(
        self, request: Dict[str, Any], bearer: Optional[str] = None
    ) -> Dict[str, Any]:
        """S5-core-P06 / ADR-0032: live paymaster sponsorship.

        The node returns `{user_op_hash, sponsorship_id, status}`; typed
        -32020/-32021/-32022 failures come from `agent_call`.
        """
        value = self.agent_call("agent_sponsorTx", [request], bearer)
        if not isinstance(value, dict):
            raise SdkError("InvalidResponse", "sponsorTx response is not an object")
        return value

    def sponsor_transaction(
        self, request: Dict[str, Any], bearer: Optional[str] = None
    ) -> Dict[str, Any]:
        value = self.agent_call("agent_sponsorTransaction", [request], bearer)
        if not isinstance(value, dict):
            raise SdkError("InvalidResponse", "sponsorTransaction response is not an object")
        return value

    def get_sponsorships(
        self, request: Dict[str, Any], bearer: Optional[str] = None
    ) -> Any:
        return self.agent_call("agent_getSponsorships", [request], bearer)

    def revoke_sponsorship(
        self, request: Dict[str, Any], bearer: Optional[str] = None
    ) -> Any:
        return self.agent_call("agent_revokeSponsorship", [request], bearer)
