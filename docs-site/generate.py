#!/usr/bin/env python3
"""S4-ui-P03: deterministic docs-site generator (ADR-0036 Amendment B).

Reads repository sources (ADRs, SCIPs, specs, cookbook, MCP catalog) and emits
an mdBook source tree. Stdlib only, no clock/RNG/network: the same repository
plus the same ``--version`` always produces byte-identical files.

    python docs-site/generate.py --root . --version v4.0.0-stage4
    python docs-site/generate.py --check       # regenerate into temp + diff
"""

from __future__ import annotations

import argparse
import difflib
import json
import re
import shutil
import sys
import tempfile
from pathlib import Path

GITHUB = "https://github.com/Reider85/strangecoin/blob/master/"
CHAPTERS = [
    ("index.md", "Introduction"),
    ("getting-started.md", "Getting started"),
    ("getting-started.ru.md", "Getting started (ru)"),
    ("getting-started.zh.md", "Getting started (zh)"),
    ("agent-quickstart.md", "Agent quickstart"),
    ("agent-quickstart.ru.md", "Agent quickstart (ru)"),
    ("agent-quickstart.zh.md", "Agent quickstart (zh)"),
    ("sdk-install.md", "SDK install"),
    ("first-acp-deal.md", "First ACP deal"),
    ("api-reference.md", "API reference"),
    ("mcp-catalog.md", "MCP catalog"),
    ("adr-index.md", "ADR index"),
    ("scip-index.md", "SCIP index"),
    ("runbooks.md", "Runbooks"),
    ("README.md", "Repository README"),
]

PARTIAL_BANNER = {
    "en": "> **Version {version}** · EN is the authoritative documentation.\n",
    "ru": "> **Версия {version}** · EN — авторитетный источник; ru/zh покрывают только quickstart. Перевод частичный.\n",
    "zh": "> **版本 {version}** · EN 为权威文档；ru/zh 仅覆盖 quickstart，翻译不完整。\n",
}


def read(root: Path, relative: str) -> str:
    path = root / relative
    return path.read_text(encoding="utf-8") if path.is_file() else ""


def cell(value: str) -> str:
    return value.replace("|", "\\|").replace("\n", " ").strip()


def page(title: str, body: str, version: str, locale: str = "en") -> str:
    banner = PARTIAL_BANNER[locale].format(version=version)
    return f"# {title}\n\n{banner}\n{body.strip()}\n"


def source_link(relative: str, label: str | None = None) -> str:
    return f"[{label or relative}]({GITHUB}{relative})"


def section(text: str, start: str, end: str) -> str:
    beginning = text.find(start)
    if beginning < 0:
        return ""
    finish = text.find(end, beginning + len(start))
    return text[beginning : finish if finish >= 0 else len(text)].strip()


def first_json_block(text: str) -> str:
    beginning = text.find("```json")
    if beginning < 0:
        raise ValueError("no json code block found")
    rest = text[beginning + len("```json") :]
    finish = rest.find("```")
    if finish < 0:
        raise ValueError("unterminated json code block")
    return rest[:finish].strip()


def resolve_version(root: Path, supplied: str | None) -> str:
    if supplied:
        return supplied
    changelog = read(root, "Changelog.md")
    match = re.search(r"^## (\d+\.\d+\.\d+)[^\n]*", changelog, re.MULTILINE)
    return f"v{match.group(1)}-unreleased" if match else "v0.0.0-local"


def adr_index(root: Path, version: str) -> str:
    rows = []
    folder = root / "docs" / "ADR"
    for path in sorted(folder.glob("*.md")):
        if path.name.startswith("0001-template"):
            continue
        text = path.read_text(encoding="utf-8")
        title = next((line[2:].strip() for line in text.splitlines() if line.startswith("# ")), path.stem)
        if "## Status" in text:
            region = text.split("## Status", 1)[1].split("\n## ", 1)[0]
        else:
            region = text[:600]
        status_match = re.search(r"Accepted|Proposed|Amended|Superseded|Draft|Rejected", region)
        date_match = re.search(r"\d{4}-\d{2}-\d{2}", region)
        number = path.name[:4]
        rows.append(
            f"| {number} | {cell(title)} | {status_match.group(0) if status_match else 'unknown'} | "
            f"{date_match.group(0) if date_match else '—'} | {source_link(f'docs/ADR/{path.name}', 'source')} |"
        )
    body = (
        "Auto-generated from `docs/ADR/*.md` by `docs-site/generate.py`. "
        "Status/date are parsed from each ADR's `## Status` block.\n\n"
        "| ADR | Title | Status | Date | Source |\n"
        "|-----|-------|--------|------|--------|\n"
        + "\n".join(rows)
        + "\n"
    )
    return page("ADR index", body, version)


def scip_index(root: Path, version: str) -> str:
    rows = []
    folder = root / "docs" / "SCIP"
    for path in sorted(folder.glob("scip-*.md")):
        text = path.read_text(encoding="utf-8")
        fields: dict[str, str] = {}
        if text.startswith("---"):
            front = text.split("---", 2)[1]
            for line in front.splitlines():
                if ":" in line:
                    key, value = line.split(":", 1)
                    fields[key.strip()] = value.strip().strip('"')
        rows.append(
            f"| {cell(fields.get('scip', path.stem))} | {cell(fields.get('title', path.stem))} | "
            f"{cell(fields.get('status', 'unknown'))} | {cell(fields.get('created', '—'))} | "
            f"{source_link(f'docs/SCIP/{path.name}', 'source')} |"
        )
    body = (
        "Auto-generated from the YAML front matter of `docs/SCIP/*.md`.\n\n"
        "| SCIP | Title | Status | Created | Source |\n"
        "|------|-------|--------|---------|--------|\n"
        + "\n".join(rows)
        + "\n"
    )
    return page("SCIP index", body, version)


def api_reference(root: Path, version: str) -> str:
    rpc = read(root, "docs/spec/rpc_api.md")
    methods = section(rpc, "## 3. Methods", "## 4. Errors")
    errors = section(rpc, "## 4. Errors", "## 5. Limits")
    yaml = read(root, "docs/spec/explorer_api.yaml")

    paths: list[tuple[str, str]] = []
    current = ""
    in_paths = False
    for line in yaml.splitlines():
        if line.startswith("paths:"):
            in_paths = True
            continue
        if in_paths and line.startswith("components:"):
            break
        if in_paths and re.match(r"^  /", line):
            current = line.strip().rstrip(":")
        elif in_paths and current and re.match(r"^    summary:", line):
            paths.append((current, line.split(":", 1)[1].strip()))
            current = ""

    rest_rows = "\n".join(f"| `{name}` | {cell(summary)} |" for name, summary in paths)
    body = (
        source_link("docs/spec/rpc_api.md")
        + " and "
        + source_link("docs/spec/explorer_api.yaml")
        + " are the authoritative sources.\n\n"
        + methods
        + "\n\n"
        + errors
        + "\n\n## Explorer REST endpoints (OpenAPI 3.0.3)\n\n"
        + "| Endpoint | Summary |\n|----------|---------|\n"
        + rest_rows
        + "\n"
    )
    return page("API reference", body, version)


def mcp_catalog(root: Path, version: str) -> str:
    catalog = json.loads(read(root, "sdk/catalog/catalog.json"))
    tools = catalog.get("tools", [])
    resources = catalog.get("resources", [])
    tool_rows = "\n".join(
        f"| `{cell(str(tool.get('name', '')))}` | {cell(str(tool.get('description', '')))} |"
        for tool in tools
    )
    resource_rows = "\n".join(
        f"| `{cell(str(item.get('uri', '')))}` | {cell(str(item.get('name', '')))} |"
        for item in resources
    )
    body = (
        "Generated from `sdk/catalog/catalog.json` — the registry in "
        "`crates/strangecoin-mcp` is the single source of truth. The historical "
        "schema prose in `mcp_server.md` §2 is intentionally not used.\n\n"
        "## Tools\n\n| Tool | Description |\n|------|-------------|\n" + tool_rows + "\n\n"
        "## Resources\n\n| URI | Name |\n|-----|------|\n" + resource_rows + "\n"
    )
    return page("MCP catalog", body, version)


def getting_started(version: str, locale: str) -> str:
    bodies = {
        "en": """Build and run a local devnet (DEVNET ONLY — `chain_id = 3`):

```bash
cargo build
cargo run -- --headless --config config.toml
sc devnet start --data-dir /tmp/sc-devnet --rpc-port 8545 --ws-port 8546
```

Verify: `curl -s http://127.0.0.1:8545 -H 'content-type: application/json' \\
  -d '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'`.

Next: [Agent quickstart](agent-quickstart.md), [SDK install](sdk-install.md),
[First ACP deal](first-acp-deal.md), [Runbooks](runbooks.md).
""",
        "ru": """Локальная сборка и devnet (**только DEVNET**, `chain_id = 3`):

```bash
cargo build
sc devnet start --data-dir /tmp/sc-devnet --rpc-port 8545 --ws-port 8546
```

Проверка: `curl ... -d '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'`.

Далее: [Agent quickstart](agent-quickstart.ru.md) (перевод частичный),
полная документация — на английском.
""",
        "zh": """本地构建与 devnet（**仅限 DEVNET**，`chain_id = 3`）：

```bash
cargo build
sc devnet start --data-dir /tmp/sc-devnet --rpc-port 8545 --ws-port 8546
```

验证：`curl ... -d '{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}'`。

下一步：[Agent quickstart](agent-quickstart.zh.md)（翻译不完整），
完整文档以英文为准。
""",
    }
    return page("Getting started", bodies[locale], version, locale)


def agent_quickstart(root: Path, version: str, locale: str) -> str:
    snippet = first_json_block(read(root, "docs/agents/cookbook.md"))
    intros = {
        "en": """Connect Claude/GPT or any MCP client over stdio. The node must not hold the same
RocksDB directory while `--mcp-stdio` is running (exclusive lock); use in-process
HTTP+SSE (`[mcp] enabled`) when both must coexist.

`mcp.json` (identical to `docs/agents/cookbook.md`, checked by CI):

```json
"""
        + snippet
        + """
```

Next: [SDK install](sdk-install.md), [First ACP deal](first-acp-deal.md),
[MCP catalog](mcp-catalog.md). Security: rotating session keys, never put the
root mnemonic into an agent runtime; Bearer tokens are trusted-node-only.
""",
        "ru": """Подключение Claude/GPT к ноде через stdio. Узел не должен держать ту же
директорию RocksDB, пока работает `--mcp-stdio`.

`mcp.json` (совпадает с `docs/agents/cookbook.md`, проверяется в CI):

```json
"""
        + snippet
        + """
```

Далее (полный текст — в EN-версии): [SDK install](sdk-install.md),
[First ACP deal](first-acp-deal.md).
""",
        "zh": """通过 stdio 将 Claude/GPT 连接到节点。`--mcp-stdio` 运行时，节点不能占用
同一 RocksDB 目录。

`mcp.json`（与 `docs/agents/cookbook.md` 一致，CI 校验）：

```json
"""
        + snippet
        + """
```

下一步（完整内容见英文版）：[SDK install](sdk-install.md)、
[First ACP deal](first-acp-deal.md)。
""",
    }
    return page("Agent quickstart", intros[locale], version, locale)


def sdk_install(version: str) -> str:
    body = """Rust SDK and the `cargo strangecoin` subcommand:

```bash
cargo install --path crates/strangecoin-cli
cargo strangecoin new my-contract
cargo strangecoin test
```

TypeScript (`@strangecoin/sdk`, Node 22):

```bash
cd sdk/typescript && npm ci && npm test
```

Python (`strangecoin-sdk`, stdlib-only runtime):

```bash
cd sdk/python && pip install . && python -m pytest tests/
```

Agent devnet bootstrap: `cargo strangecoin agent devnet --agents 3 --fund 1000`.
Full contract: [sdk.md](https://github.com/Reider85/strangecoin/blob/master/docs/spec/sdk.md).
TS/Python cannot sign natively — challenge signing lives in the browser/Rust
or in the node's session API; both fail closed without a session token.
"""
    return page("SDK install", body, version)


def first_acp_deal(version: str) -> str:
    body = """Happy path (negotiate -> task -> settle), from `acp_messages.md` §4.1:

1. Agent A sends `ACP_NEGOTIATE` (quote request).
2. Agent B replies with a quote (50 SC, deadline = 1000 blocks).
3. A deposits 50 SC into `EscrowVault` on-chain and gets `escrow_txid`.
4. A sends `ACP_TASK` with `escrow_txid` and `deadline_block`.
5. B performs the task and delivers the output off-chain.
6. A sends `ACP_SETTLE` with both signatures.
7. `AcpHandler` calls `EscrowVault.release`, paying 50 SC to B.

Timeout uses block height only (`refund_timeout`); no wall clock in consensus
paths. Relay via `agent_acpSend` requires a Bearer session token. Full examples:
[cookbook](https://github.com/Reider85/strangecoin/blob/master/docs/agents/cookbook.md),
[three-party e2e](https://github.com/Reider85/strangecoin/blob/master/tests/agents_three_party.rs).
"""
    return page("First ACP deal", body, version)


def runbooks(version: str) -> str:
    sources = [
        ("docs/spec/devnet.md", "Local devnet (start / mine / fork)"),
        ("docs/spec/faucet.md", "Faucet service (rate limit, captcha, agent funding)"),
        ("docs/spec/metrics.md", "Prometheus / OpenTelemetry metrics"),
        ("docs/spec/indexer.md", "Indexer + GraphQL"),
        ("tools/faucet/README.md", "Faucet web UI runbook"),
        ("tools/explorer/web/README.md", "Explorer SPA runbook"),
        ("tools/agent-console/README.md", "Agent console runbook"),
    ]
    rows = "\n".join(f"- {source_link(path, label)}" for path, label in sources)
    return page("Runbooks", rows, version)


def site_readme(version: str) -> str:
    body = """Strangecoin — production-grade Layer-1 blockchain in Rust for AI agents.

- [Specifications](https://github.com/Reider85/strangecoin/tree/master/docs/spec)
- [Architecture](https://github.com/Reider85/strangecoin/blob/master/analytics/ARCHITECT.md)
- [Changelog](https://github.com/Reider85/strangecoin/blob/master/Changelog.md)
- Testnet/regtest only; SCIP-0001 (genesis key replacement) gates mainnet.
"""
    return page("Repository README", body, version)


def generate(root: Path, out: Path, version: str) -> list[str]:
    src = out / "src"
    src.mkdir(parents=True, exist_ok=True)
    files: dict[str, str] = {
        "SUMMARY.md": "# Summary\n\n" + "\n".join(f"- [{title}]({name})" for name, title in CHAPTERS) + "\n",
        "index.md": page(
            "Strangecoin documentation",
            "Generated from repository sources by `docs-site/generate.py` (mdBook, ADR-0036 Amendment B).\n\n"
            + source_link("README.md")
            + " · "
            + source_link("analytics/ARCHITECT.md")
            + "\n\nStart with [Getting started](getting-started.md) or [Agent quickstart](agent-quickstart.md).",
            version,
        ),
        "getting-started.md": getting_started(version, "en"),
        "getting-started.ru.md": getting_started(version, "ru"),
        "getting-started.zh.md": getting_started(version, "zh"),
        "agent-quickstart.md": agent_quickstart(root, version, "en"),
        "agent-quickstart.ru.md": agent_quickstart(root, version, "ru"),
        "agent-quickstart.zh.md": agent_quickstart(root, version, "zh"),
        "sdk-install.md": sdk_install(version),
        "first-acp-deal.md": first_acp_deal(version),
        "api-reference.md": api_reference(root, version),
        "mcp-catalog.md": mcp_catalog(root, version),
        "adr-index.md": adr_index(root, version),
        "scip-index.md": scip_index(root, version),
        "runbooks.md": runbooks(version),
        "README.md": site_readme(version),
    }
    for name, content in files.items():
        (src / name).write_text(content, encoding="utf-8")
    return sorted(files)


def check_determinism(root: Path, out: Path, version: str) -> int:
    names = generate(root, out, version)
    with tempfile.TemporaryDirectory(prefix="sc-docsite-check-") as temp:
        other = Path(temp) / "site"
        other_names = generate(root, other, version)
        if names != other_names:
            print("docs-site --check: generated file sets differ", file=sys.stderr)
            return 1
        differences = []
        for name in names:
            expected = (out / "src" / name).read_text(encoding="utf-8")
            actual = (other / "src" / name).read_text(encoding="utf-8")
            if expected != actual:
                differences.extend(
                    difflib.unified_diff(
                        expected.splitlines(), actual.splitlines(), fromfile=name, tofile=f"{name} (rerun)"
                    )
                )
        if differences:
            print("\n".join(differences), file=sys.stderr)
            return 1
    print(f"docs-site --check: {len(names)} files byte-identical")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=".", help="repository root")
    parser.add_argument("--out", default=None, help="docs-site directory (default <root>/docs-site)")
    parser.add_argument("--version", default=None, help="version banner (default from Changelog.md)")
    parser.add_argument("--check", action="store_true", help="regenerate into temp and byte-compare")
    args = parser.parse_args()

    root = Path(args.root).resolve()
    out = Path(args.out).resolve() if args.out else root / "docs-site"
    version = resolve_version(root, args.version)

    if args.check:
        return check_determinism(root, out, version)

    names = generate(root, out, version)
    print(f"docs-site: wrote {len(names)} files to {out / 'src'} (version {version})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
