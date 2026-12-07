# Documentation website contract (S4-ui-P03)

**Status:** Implemented 2026-12-07 (`[S4-ui-P03]`), spec v1.0.
**Generator decision:** ADR-0036 Amendment B (mdBook 0.4.52 + stdlib Python).
**Artifact:** `docs-site/`, deployed by `.github/workflows/pages.yml` as a single
Pages artifact (docs at `/`, SPAs under `/explorer/`, `/console/`, `/faucet/`).

## 1. Source map

| Site page | Repository source |
|-----------|-------------------|
| `index.md`, `README.md` | `README.md`, `analytics/ARCHITECT.md` |
| `getting-started.md` | `README.md` build/run, `tools/devnet/README.md`, `docs/spec/devnet.md` |
| `agent-quickstart.md` | `docs/agents/cookbook.md` (a)–(e), `docs/spec/mcp_server.md` §9.1 |
| `sdk-install.md` | `docs/spec/sdk.md` §11, `sdk/typescript/README.md`, `sdk/python/README.md` |
| `first-acp-deal.md` | `docs/spec/acp_messages.md` §4.1, `tests/agents_three_party.rs` |
| `api-reference.md` | `docs/spec/rpc_api.md` §3, `docs/spec/explorer_api.yaml` |
| `mcp-catalog.md` | `sdk/catalog/catalog.json` (authoritative registry) |
| `adr-index.md` | `docs/ADR/*.md` (auto-generated) |
| `scip-index.md` | `docs/SCIP/*.md` (auto-generated from YAML front matter) |
| `runbooks/*.md` | `docs/spec/{devnet,faucet,metrics,indexer}.md`, `tools/*/README.md` |

The MCP catalog comes from `sdk/catalog/catalog.json`, not from the historical
schema prose in `mcp_server.md` §2 (declared stale at `mcp_server.md:649-657`).

## 2. Generator CLI

```
python docs-site/generate.py --root . --version <tag> [--out docs-site]
python docs-site/check_links.py docs-site/src
python docs-site/check_snippets.py
```

- Stdlib only, deterministic: same repo + same `--version` → byte-identical
  output. `--check` regenerates into a temp dir and diffs.
- ADR index parses `# ADR-NNNN: Title` plus the first `## Status` block
  (`Accepted|Proposed|Amended` + optional `YYYY-MM-DD`); outliers without a
  status get `status unknown` rather than a fabricated date. Sorted by number.
- SCIP index parses the YAML front matter documented at `docs/SCIP/README.md:18-27`
  (one-line `key: value` parser, no PyYAML dependency).
- Version banner: `--version` (CI: `git describe --tags --abbrev=0 --always`,
  checkout `fetch-depth: 0`), fallback `Changelog.md` 4.0.0 Unreleased.
- Output `docs-site/src/` + `docs-site/book/` are gitignored; only scripts,
  `book.toml` and this spec are committed.

## 3. Link check

`check_links.py` scans every generated Markdown file for relative links:
`target.md`, `target.md#anchor`, `./`, `../` forms; verifies that the target
file exists in the generated tree or the source repo. Absolute `http(s)` links
are counted and skipped (no network in CI gates). Broken relative links → exit
1 with path + line. ADR/SCIP index entries are checked as links, so a deleted
or renamed ADR fails the gate.

## 4. mcp.json snippet gate

`check_snippets.py` extracts the `mcpServers.strangecoin` JSON block from
`docs/agents/cookbook.md:15-24`, from the generated `agent-quickstart.md`, and
from `tools/agent-console/src/pages/McpCatalog.tsx` (`STDIO_SNIPPET`, with its
`<path>` placeholder normalised). All three must be byte-identical after
normalisation; otherwise exit 1. `tests/docs_quickstart_smoke.rs` spawns the
built `strangecoin --mcp-stdio` with the cookbook snippet (binary path and
`--mcp-data-dir` substituted) against a fresh devnet data dir, sends
`initialize`/`tools/list`, and checks the 7 tool names in
`sdk/catalog/catalog.json`.

## 5. Pages build

1. Python: `generate.py` → `mdbook build` (`docs-site/book.toml`, `site-url =
   "/strangecoin/"`, EN primary).
2. Node 22.23.5: `npm ci && npm run build` in `tools/explorer/web/`,
   `tools/agent-console/`, `tools/faucet/web/`.
3. Stage into one directory: book → root, explorer `dist/` → `explorer/`,
   console `dist/` → `console/`, faucet `dist/` → `faucet/`.
4. `upload-pages-artifact@v5` + a single `deploy-pages@v5` job.

SPA routing is hash-based (`#/tx/…`), so no server rewrites are needed under a
subpath (`ADR-0036` deviation 3). `pages.yml` keeps `workflow_dispatch` and the
fork-PR guard; the `GITHUB-P09` "ADR-only must not trigger Pages" filter is
superseded because ADR changes now regenerate the index.

## 6. i18n

EN is the full, authoritative site. `getting-started.md` and
`agent-quickstart.md` also exist as `*.ru.md` / `*.zh.md` with a visible banner:
"EN is authoritative; ru/zh cover quickstart pages only". No claim of 100% site
translation; this is an explicit scope decision, not an omission.

## 7. Tests / evidence

`python docs-site/generate.py --check`, `check_links.py`, `check_snippets.py`,
`tests/docs_quickstart_smoke.rs`, plus CI jobs `source-gates` (docs gates) and
the Pages `build`/`deploy` chain. CI-run results are locally unverifiable (no
`gh` CLI / no Node on the developer host); recorded here as FBP rather than
claimed as verified.

## 8. FBP

1. mdBook instead of Zola (ADR-0036 Amendment B) — reuse of the pinned pipeline.
2. Generated site sources are gitignored; only generators are reviewed in diff.
3. External links are not network-checked in CI.
4. Live `uvx mcp-cli` round-trip stays env-gated (`STRANGECOIN_MCP_CLI_TEST=1`);
   the smoke uses the actual `strangecoin --mcp-stdio` binary instead.
5. The stale tracked `gh-pages/` directory (manual branch-era content, invalid
   `book.toml`) is left untouched; the live site comes from the CI artifact flow.
6. Version banner uses a tag injected by CI; local runs default to Changelog.
