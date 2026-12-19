# strangecoin-sdk (Python)

Pure-Python agent SDK for Strangecoin (AI-P05). Standard library only; no Rust
toolchain, no native wheel, no `pyo3`.

```bash
pip install .
python -m pytest tests/
```

```python
from strangecoin_sdk.rpc import RpcClient, http_transport

rpc = RpcClient(http_transport("http://127.0.0.1:8545/rpc"))
print(rpc.chain_id(), rpc.block_number())
```

Framework wrappers (`langchain_tools`, `autogen_tools`, `crewai_tools`) import
their framework lazily and raise `SdkError(kind="FrameworkNotInstalled")` when
it is absent — no fake tool is registered. MCP/ACP relay still fails closed
without an injected transport/session (ADR-0028 Amendment B, AI-P09). Since
S5-core-P06 / ADR-0032 `RpcClient.sponsor_tx` and `AcpClient.sponsored_tx` are
live `agent_sponsorTx` wrappers: the node returns `{user_op_hash,
sponsorship_id, status}`; `-32020/-32021/-32022` are typed paymaster errors and
a genuine `-32601` stays `NotAvailable`. `get_sponsorships` /
`revoke_sponsorship` are typed helpers for the other live methods.

Determinism: canonical JSON sorts keys; no wall clock, RNG or network jitter
enters any returned value.
