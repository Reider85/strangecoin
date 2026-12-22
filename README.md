# Strangecoin

⭐ 11 stars


**A production-grade Layer-1 blockchain for AI agents, written from scratch in Rust — MCP-native, ACP-native, Noise-encrypted P2P, WASM smart contracts, Erlay.**

![Strangecoin professional UI — 30-second demo](assets/strangecoin-demo.gif)

*(30-second demo of the Stage 4 professional UI: node dashboard, wallet, tx detail with witness proof, indexed ACP agent activity. Full quality: [`assets/strangecoin-demo.mp4`](assets/strangecoin-demo.mp4) · full documentation: [`analytics/README.md`](analytics/README.md))*

[![CI](https://github.com/Reider85/strangecoin/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/Reider85/strangecoin/actions/workflows/ci.yml)
[![GitHub release](https://img.shields.io/github/v/release/Reider85/strangecoin?include_prereleases&label=version)](https://github.com/Reider85/strangecoin/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Testnet Only](https://img.shields.io/badge/status-testnet--only-FFB347)](docs/SCIP/scip-0001-genesis-key-replacement.md)
[![AI-Agent Ready](https://img.shields.io/badge/AI--agent-MCP%20%7C%20ACP%20%7C%20JSON--RPC-blueviolet)](docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md)
[![GitHub stars](https://img.shields.io/github/stars/Reider85/strangecoin?style=social)](https://github.com/Reider85/strangecoin/stargazers)

---

## Why you should care

- **11 crates, ~95k lines of Rust, 1,453 passing tests (160 suites)** — PoW consensus, WASM VM, Noise-encrypted P2P with Erlay, RocksDB storage with stateless witnesses and snapshot sync
- **MCP server built in** — your LLM reads chain state and submits transactions as tools (`get_block`, `get_balance`, `submit_tx`, `call_contract`, …), no custom plugin
- **ACP wire protocol** — agents negotiate tasks, escrow payments and settle peer-to-peer (`ACP_NEGOTIATE` → `ACP_TASK` → `ACP_SETTLE`)
- **Full developer stack** — `eth_*` / `sc_*` / `agent_*` JSON-RPC, Rust + TypeScript + Python SDK, one-command devnet, block explorer backend, testnet faucet, indexer with GraphQL, Prometheus metrics
- **Professional UI** — 5 screens, design tokens, dark/light, i18n (en/ru/zh), WCAG AA audited

## Quick start

```bash
git clone https://github.com/Reider85/strangecoin.git
cd strangecoin
cargo build --release

cargo run --release -- --headless          # run a node
cargo run --release -- --headless --mcp-stdio   # expose it as an MCP server
cargo run --release --bin sc -- devnet start    # one-command regtest + 10 funded agent wallets
```

## Learn more

**The full documentation — architecture, API surface, prompt-by-prompt stage coverage, roadmap — lives in [`analytics/README.md`](analytics/README.md).**

[Landing page](https://reider85.github.io/strangecoin/) · [Documentation site](https://reider85.github.io/strangecoin/docs/) · [Specs](docs/spec/) · [ADRs](docs/ADR/) · [Changelog](Changelog.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)

> **Testnet only.** The genesis key is burned; mainnet is gated behind [SCIP-0001](docs/SCIP/scip-0001-genesis-key-replacement.md). Do not send real value.

**Star it · Fork it · Try to break it · Point your agents at it.**
