import unittest

from strangecoin_sdk.acp import AcpClient
from strangecoin_sdk.frameworks import langchain_tools
from strangecoin_sdk.mcp import McpHttpClient
from strangecoin_sdk.rpc import RpcClient, SdkError, canonical_json


def mock_transport(method, params, request_id, bearer=None):
    result = {}
    if method == "eth_chainId":
        result = "0x3"
    if method == "eth_getBalance":
        result = "0x64"
    if method.startswith("agent_"):
        return {"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "no agent_* server (AI-P06)"}}
    return {"jsonrpc": "2.0", "id": request_id, "result": result}


class SdkTests(unittest.TestCase):
    def test_rpc_reads_are_quantities(self):
        rpc = RpcClient(mock_transport)
        self.assertEqual(rpc.chain_id(), 3)
        self.assertEqual(rpc.get_balance("rsc1x"), 100)

    def test_canonical_json_sorts_keys(self):
        self.assertEqual(canonical_json({"b": 1, "a": {"d": 2, "c": 3}}),
                         '{"a":{"c":3,"d":2},"b":1}')

    def test_mcp_without_transport_fails_closed(self):
        with self.assertRaises(SdkError) as ctx:
            McpHttpClient().tools()
        self.assertEqual(ctx.exception.kind, "Mcp")

    def test_acp_relay_without_seam_fails_closed(self):
        with self.assertRaises(SdkError) as ctx:
            AcpClient("02" + "ab" * 32).relay_send(b"\x01")
        self.assertEqual(ctx.exception.kind, "AcpRelayUnavailable")
        with self.assertRaises(SdkError) as ctx:
            AcpClient("02" + "ab" * 32).sponsored_tx({})
        self.assertEqual(ctx.exception.kind, "AcpRelayUnavailable")

    def test_sponsor_tx_is_a_deterministic_mock_round_trip(self):
        seen = {}

        def sponsor_transport(method, params, request_id, bearer=None):
            seen["method"] = method
            seen["params"] = params
            seen["bearer"] = bearer
            return {
                "jsonrpc": "2.0",
                "id": request_id,
                "result": {
                    "user_op_hash": "0x" + "11" * 32,
                    "sponsorship_id": "sp-1",
                    "status": "sponsored",
                },
            }

        request = {
            "session_id": "session-0",
            "unsigned_tx": {"type": "transfer", "to": "rsc1...", "amount": "1"},
            "paymaster_address": "rsc1paymaster",
        }
        rpc = RpcClient(sponsor_transport)
        response = rpc.sponsor_tx(request, "session-token")
        self.assertEqual(seen["method"], "agent_sponsorTx")
        self.assertEqual(seen["params"], [request])
        self.assertEqual(seen["bearer"], "session-token")
        self.assertEqual(response["user_op_hash"], "0x" + "11" * 32)
        self.assertEqual(response["sponsorship_id"], "sp-1")
        self.assertEqual(response["status"], "sponsored")
        self.assertEqual(RpcClient(sponsor_transport).sponsor_tx(request, "session-token"), response)

        acp = AcpClient("02" + "ab" * 32, rpc=rpc, session_token="session-token")
        self.assertEqual(acp.sponsored_tx(request), response)

    def test_sponsor_typed_errors_and_not_available(self):
        for code, kind in (
            (-32020, "SponsorQuotaExceeded"),
            (-32021, "PaymasterInsolvent"),
            (-32022, "SponsorPolicyDenied"),
        ):
            def failing_transport(method, params, request_id, bearer=None, code=code):
                return {
                    "jsonrpc": "2.0",
                    "id": request_id,
                    "error": {"code": code, "message": "denied"},
                }

            with self.assertRaises(SdkError) as ctx:
                RpcClient(failing_transport).sponsor_tx({})
            self.assertEqual(ctx.exception.kind, kind)
        with self.assertRaises(SdkError) as ctx:
            RpcClient(mock_transport).sponsor_tx({})
        self.assertEqual(ctx.exception.kind, "NotAvailable")

    def test_agent_method_not_found_maps_to_not_available(self):
        with self.assertRaises(SdkError) as ctx:
            RpcClient(mock_transport).agent_call("agent_getSession")
        self.assertEqual(ctx.exception.kind, "NotAvailable")

    def test_sign_and_submit_batch_typed_helper(self):
        seen = {}

        def batch_transport(method, params, request_id, bearer=None):
            seen["method"] = method
            seen["params"] = params
            seen["bearer"] = bearer
            return {
                "jsonrpc": "2.0",
                "id": request_id,
                "result": {"batch_id": "b1", "total_count": 3, "status": "queued"},
            }

        request = {"batch_id": "b1", "transactions": [1, 2, 3]}
        response = RpcClient(batch_transport).sign_and_submit_batch(
            request, "session-token"
        )
        self.assertEqual(seen["method"], "agent_signAndSubmitBatch")
        self.assertEqual(seen["params"], [request])
        self.assertEqual(seen["bearer"], "session-token")
        self.assertEqual(response["total_count"], 3)

    def test_sign_and_submit_batch_not_available_is_typed(self):
        with self.assertRaises(SdkError) as ctx:
            RpcClient(mock_transport).sign_and_submit_batch({})
        self.assertEqual(ctx.exception.kind, "NotAvailable")

    def test_langchain_wrapper_is_lazy(self):
        try:
            import langchain_core  # noqa: F401
        except ImportError:
            with self.assertRaises(SdkError) as ctx:
                langchain_tools(RpcClient(mock_transport))
            self.assertEqual(ctx.exception.kind, "FrameworkNotInstalled")


if __name__ == "__main__":
    unittest.main()
