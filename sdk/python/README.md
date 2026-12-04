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
it is absent — no fake tool is registered. MCP/ACP relay and sponsored tx are
typed stubs (ADR-0028 Amendment B, AI-P09, ADR-0032).

Determinism: canonical JSON sorts keys; no wall clock, RNG or network jitter
enters any returned value.
