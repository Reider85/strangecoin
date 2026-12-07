# docs-site (S4-ui-P03)

Generated mdBook documentation site. Generator decision: ADR-0036 Amendment B.
Contract: `docs/spec/docs_site.md`. Published by `.github/workflows/pages.yml`
at `/` with the three SPAs in `/explorer/`, `/console/`, `/faucet/`.

## Commands

```bash
python docs-site/generate.py --root . --version "$(git describe --tags --abbrev=0 --always)"
python docs-site/generate.py --check                 # byte-identical rerun
python docs-site/check_links.py docs-site/src        # offline relative-link gate
python docs-site/check_snippets.py                    # mcp.json copy gate
cd docs-site && mdbook build                          # -> docs-site/book/
```

`docs-site/src/` and `docs-site/book/` are gitignored: the generators are the
reviewable source, the output is deterministic. Python ≥3.9, stdlib only.

## Source map

`generate.py` reads `README.md`, `analytics/ARCHITECT.md`, `docs/ADR/*.md`,
`docs/SCIP/*.md`, `docs/spec/rpc_api.md`, `docs/spec/explorer_api.yaml`,
`docs/agents/cookbook.md`, `sdk/catalog/catalog.json` and the SDK/runbook
READMEs. It emits 15 chapters including auto-generated ADR/SCIP indexes and
the MCP tool/resource catalogue. The ADR index parses `# ADR-NNNN` titles and
the first `## Status` block; the SCIP index parses YAML front matter.

EN is primary; `getting-started` and `agent-quickstart` have partial ru/zh
versions with an explicit banner. No 100%-translation claim.

## FBP

- mdBook instead of Zola (reuse of the pinned `pages.yml` toolchain).
- External links are counted but not fetched in the CI link-check.
- Version banner comes from `--version` (CI `git describe`, checkout with tags);
  local runs fall back to the top heading of `Changelog.md`.
- The stale tracked `gh-pages/` directory is not used; Pages is deployed from
  the single CI artifact.
