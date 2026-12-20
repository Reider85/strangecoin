# Agent cookbook (AI-P09)

Практические рецепты подключения ИИ-агентов к Strangecoin. Все примеры —
**DEVNET ONLY** (`chain_id = 3`), детерминированы и не содержат wall clock/RNG
в консенсус-путях. Источник истины для MCP-каталога — реестр
`crates/strangecoin-mcp` (`tools::names()`, `tools::schemas()`,
`resources::list()`); сгенерированные хелперы в трёх SDK не редактируются
вручную (`sdk/catalog/catalog.json`, `src/generated/mcp_catalog.*`).

## (a) Claude / GPT: подключение к ноде (`mcp.json`)

Stdio-транспорт (рекомендуется для локального агента; узел должен быть
остановлен на том же `storage.path`, либо используйте in-process HTTP):

```json
{
  "mcpServers": {
    "strangecoin": {
      "command": "strangecoin",
      "args": ["--mcp-stdio", "--mcp-data-dir", "/tmp/sc-mcp"]
    }
  }
}
```

HTTP+SSE (узел с `[mcp] enabled = true`, Noise-XX handshake над POST):

```json
{
  "mcpServers": {
    "strangecoin": {
      "url": "http://127.0.0.1:9001/mcp",
      "transport": "sse"
    }
  }
}
```

Клиентские хелперы типизированы: Rust `McpClient::tool_get_block/get_balance/
get_nonce/submit_tx/call_contract/estimate_fee/subscribe_events` и
`resource_tip/block/tx/contract`; TS `McpHttpClient.toolGet*` /
`resource*`; Python `McpHttpClient.tool_get_*` / `resource_*`.

## (b) LangChain: tool `get_balance` / `submit_tx`

```python
from strangecoin_sdk.frameworks import langchain_tools
from strangecoin_sdk.rpc import RpcClient, http_transport

rpc = RpcClient(http_transport("http://127.0.0.1:8545/rpc"))
chain_id = rpc.chain_id()          # 3 в devnet
balance = rpc.get_balance("rsc1...")
tools = langchain_tools(rpc)       # ленивый импорт langchain_core
```

`submit_tx` требует подписанной транзакции: узел намеренно отвечает
`SigningNotSupported` на `eth_sendTransaction`. Подпись живёт в агенте
(HD-ключ, `crates/strangecoin-wallet`), в узел отправляется только
`eth_sendRawTransaction`.

## (c) AutoGen: двух-агентная ACP-сделка

```python
from strangecoin_sdk.acp import AcpClient
from strangecoin_sdk.rpc import RpcClient, http_transport

rpc = RpcClient(http_transport("http://127.0.0.1:8545/rpc"))
acp = AcpClient(agent_id="02...", rpc=rpc, session_token="<session>")
message = AcpClient.negotiate_message("02...a", "02...b", 1, {"task": "audit"})
# подпись кадра делает Rust-рантайм агента (детерминированный RFC 6979);
# TS/Python релеят уже подписанные байты через доверенный узел:
# acp.relay_send(signed_wire_frame)
```

Порядок сообщений (`0x0E..=0x11`): NEGOTIATE → TASK → SETTLE (или REVOKE).
Рельец `agent_acpSend` применяет **тот же** `AcpHandler`, что и direct-P2P:
проверка подписи, party-check, write-ahead nonce (#25), escrow #24,
состояние жизненного цикла AI-P08. Rate limit — per-session токен-бакет API.

## (d) CrewAI: задача с escrow-оплатой

```python
from strangecoin_sdk.acp import AcpClient

# task_hash = blake3(canonical_json(task_spec)) — совпадает с ADR-0030 A
spec = {"task": "review", "deadline_height": 1000}
signature_payload = AcpClient.signing_bytes(
    AcpClient.negotiate_message("02...a", "02...b", 1, spec), "02...a"
)
```

Средства двигаются on-chain через `RealEscrowVault` (AI-P08):
`deposit → release/refund`, подтверждение receipt'а обязательно; timeout —
только по высоте (`height > deadline`), sweeping узла по
`[acp] lifecycle_sweep_every_blocks`.

## (d′) Sponsored tx для агента с нулевым балансом (S5-core-P06, ADR-0032)

Paymaster платит gas за действие агента, у которого нет средств. Живой
`agent_sponsorTx` (узел с `[rpc] agent_enabled` и развёрнутый
paymaster-контракт из ADR-0032) принимает `session_id`, `unsigned_tx`,
`paymaster_address` и необязательные `agent_id`/`method`/`gas`, возвращая
`{user_op_hash, sponsorship_id, status}`:

```python
from strangecoin_sdk.rpc import RpcClient, http_transport

rpc = RpcClient(http_transport("http://127.0.0.1:9002/rpc"))
assert rpc.get_balance("rsc1agent-zero") == 0  # баланс агента = 0
result = rpc.sponsor_tx(
    {
        "session_id": "session-0",
        "unsigned_tx": {"type": "transfer", "to": "rsc1...", "amount": "10"},
        "paymaster_address": "rsc1paymaster...",
    },
    bearer="<session-token>",
)
assert result["status"] == "sponsored"
print(result["user_op_hash"], result["sponsorship_id"])
```

Типированные отказы: `-32020 QuotaExceeded`, `-32021 PaymasterInsolvent`,
`-32022 PolicyDenied`; `-32601` остаётся `NotAvailable` для узла без живого
`agent_*` surface. Никаких фабрикованных txid: SDK возвращает только то, что
ответил узел. Rust/TS/Python-хелперы — `AgentClient::sponsor_tx`,
`RpcClient.sponsorTx` / `sponsor_tx` и `AcpClient.sponsored_tx`; живая
реализация RPC-методов и контракта находится на стороне узла (`src/**`,
`crates/strangecoin-api/**`), этот cookbook описывает только клиентский вызов.

## (d″) Fee-aware агент: оценка задачи ДО negotiate (S5-mcp-P01)

Перед `AcpClient.negotiate_message` (секция (c)) агент считает реальную цену
через MCP-инструменты экономики — это детерминированная формула от заголовка
родительского блока, а не «мнение» модели и не системные часы:

```rust
use strangecoin_sdk::mcp_client::McpClient;

let mut mcp = McpClient::connect_stdio(server).await?;
let quote: serde_json::Value = mcp
    .tool_estimate_fee(serde_json::json!({"type": "call", "to": target}))
    .await?;
let base = quote["base_fee_per_gas"].as_u64().unwrap_or(0);
let tip = quote["suggested_tip_per_gas"].as_u64().unwrap_or(0);
let max_fee = quote["max_fee"].as_u64().unwrap_or(0); // base + tip
assert_eq!(max_fee, base + tip);

let history = mcp.tool_fee_history(8, None, Some(8)).await?;
let costs: serde_json::Value = rpc.estimate_task_cost(&task_spec).await?;
assert_eq!(costs["base_fee_per_gas"], base); // parity с agent_estimateTaskCost
```

`fee_history` — постраничный (`cursor`/`limit`, `nextCursor`), его
`baseFeePerGas` совпадает с `eth_feeHistory`. Для zero-balance агента после
оценки вызывается `paymaster_quote` (read-only, квоту не расходует) и только
затем `agent_sponsorTx` из секции (d′). `submit_userop` — write-инструмент,
требует `session_token` на обоих транспортах; без него typed `-32002`.
Все имена инструментов берутся из сгенерированного каталога
(`sdk/catalog/catalog.json`), ручные литералы в SDK-хелперах запрещены.

## (b′) Batched transfer (BF-S4-P05) — остаётся корректным

Batched transfer по-прежнему допустим и не заменяется спонсорством: один
внешний `Call` с тремя записями — одна подпись, три деривированных txid.
Исполняемый Rust-сценарий:

```bash
cargo run -p strangecoin-sdk --example agent_cookbook
```

Он деплоит общий `BatchExecutor` WAT
(`crates/strangecoin-vm-wasm/examples/batch_executor.rs`, единый источник для
RPC-пути), кодирует три `BatchEntry` через `strangecoin_core::batch::
encode_execute`, отправляет один `Call` на in-process devnet и проверяет
балансы трёх получателей. Живой RPC-путь — `agent_signAndSubmitBatch` в
`tests/agent_rpc.rs` (с BF-S4-P07 его e2e гоняется в CI с `--features indexer`);
для TypeScript/Python добавлены типизированные хелперы
`signAndSubmitBatch` / `sign_and_submit_batch` и env-gated примеры
(`examples/agent_cookbook/{typescript,python}/batched_transfer.*`, нужны живой
узел с `[rpc] agent_signer = "node_seed"`, задеплоенный `BatchExecutor` и токен
сессии). Без них хелперы fail-closed с `NotAvailable`. Примеры (a) читают живой
узел в CI через `STRANGECOIN_AGENT_RPC_URL` (см. «CI smoke» ниже).

## (e) Security notes

- **Session keys rotating**: `AgentWallet::rotate_session()` — счётчик, не
  время; сессия живёт по высоте (`agent_ttl_blocks`) в `meta` CF.
- **Root mnemonic** — только в зашифрованном keystore (AES-256-GCM/PBKDF2),
  никогда в конфиге, логах или переменных рантайма агента.
- **Доверенный узел**: `agent_acpSend` — relay через *собственный* узел
  агента, не gossip через третьих пиров (ADR-0030). Узел видит подписанные
  payload'ы и может их отозвать; не используйте чужой RPC-релей.
- **Токен сессии** передаётся в `Authorization: Bearer <SessionToken>`;
  подпись токена проверяется, права `SubmitTransaction|ManageBatches`.
- **Никаких фабрикаций**: недоступные данные — typed error (`-32017`,
  `-32018`, `-32019`, `-32020`, `-32021`, `-32022`, `-32040`, `-32048..-32051`),
  не заглушки; `-32020/-32021/-32022` — квоты/неплатёжеспособность/политика
  paymaster-а (S5-core-P06).

## CI smoke

- Python (b): `cd sdk/python && python -m pytest tests/` — локально
  проверено (Python 3.11.9).
- TypeScript (a): `cd sdk/typescript && npm install && npm test` — только CI
  (на хосте разработчика нет Node.js; FBP в `docs/spec/sdk.md` §11.6).
- Rust parity: `cargo test --test agent_acp_relay` — direct-vs-relay через
  `:9002` и `:8545`.
- Batch (b′): `cargo run -p strangecoin-sdk --example agent_cookbook` —
  детерминированный in-process codec+WAT smoke.
- BF-S4-P07: `cargo test --test cookbook_live_smoke` запускает **сами** файлы
  `examples/agent_cookbook/{python,typescript}/single_agent_on_chain_read.*`
  против in-process узла (`STRANGECOIN_AGENT_RPC_URL`), а не mock-транспорт;
  `cargo test --features indexer --test agent_rpc` гоняет живой
  session→batch→block→indexer→getActivity путь. env-gated остаются только
  batched-transfer примеры TypeScript/Python: им нужен внешний токен сессии и
  задеплоенный `BatchExecutor` (причина — внешняя зависимость, не в CI).
  Python-нога живого smoke проверена локально; TypeScript-нога на хосте
  разработчика пропускается (нет Node.js / `sdk/typescript/dist`) и
  верифицируется только в CI — FBP по прецеденту `docs/spec/sdk.md` §11.6.
