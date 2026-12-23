# ui_web.md — Strangecoin Web Explorer SPA (S4-ui-P01)

**Status**: Implemented (2026-12-06). Stack decision: `docs/ADR/0036-web-ui-stack.md`.
**Backend contract**: `docs/spec/explorer_api.yaml` / `explorer_api.md` (S4-core-P05).
**Source**: `tools/explorer/web/` (SolidJS + Vite + TypeScript, hash routing).

## 1. Scope

Ten browser pages over the read-only explorer REST API and, optionally, the
JSON-RPC `sc_*` surface (6 pages in S4-ui-P01, `#/fees` in S5-ui-P01,
`#/userops`, `#/userop/:hash`, `#/paymaster/:address` in S5-ui-P02). Desktop
egui UI is unaffected (`ADR-0031` remains authoritative there). No consensus
or backend changes are part of this prompt.

## 2. Routes and data sources

| SPA route | Data | Backend |
|---|---|---|
| `#/` (overview) | tip, chain id, API version, latest 10 blocks | `GET /health`, `GET /api/v1/blocks?limit=10`; optional `sc_getTip` |
| `#/block/<height\|hash>` | block fields + tx page | `GET /api/v1/blocks?cursor=<height>&limit=1` (hash → `GET /api/v1/search?q=<hash>` first), `GET /api/v1/blocks/{selector}/txs` |
| `#/tx/<txid>` | detail, receipt, tip-only events, witness | `GET /api/v1/txs/{txid}`, `GET /api/v1/events?limit=100`, optional `sc_getWitness` |
| `#/address/<addr>` | balance, nonce, type, bounded history | `GET /api/v1/addresses/{addr}` |
| `#/contract/<addr>` | code size/hash, storage root, ABI/verification markers | `GET /api/v1/contracts/{addr}` |
| `#/fees` | EIP-1559 fee history, presets, burn/tip split, gas gauge | `GET /api/v1/fees`, `GET /api/v1/blocks?limit=1` (S5-ui-P01) |
| `#/userops` | pooled UserOps + height-keyed lifecycle, sponsor column | `GET /api/v1/userops` (S5-ui-P02 / ADR-0024 Am.G) |
| `#/userop/<hash>` | lifecycle rows, pool entry, tip receipt, sponsor | `GET /api/v1/userops/{hash}` |
| `#/paymaster/<address>` | deposit, floor, quota, policy availability flags | `GET /api/v1/paymaster/{address}` |
| `#/search?q=<q>` | txid/height/hash/address hit | `GET /api/v1/search?q=` |

`TxDetail.sponsor` (sponsor badge) is derived strictly from real EntryPoint
`0x08` bundle paymaster data; absent data produces no badge, never a stub.

`SearchHit.url` deep links from the backend are used verbatim (with the hash
router prefix). A `0x`-prefixed block hash is stripped by
`normalizeBlockSelector` before calling `/blocks/{hash}/txs`: the real facade's
`block_by_hash` does not strip `0x` (FBP below).

## 3. Configuration (no hardcoded API origin)

`tools/explorer/web/public/explorer-config.json` (copied into the build):

```json
{ "apiBaseUrl": "", "rpcUrl": null }
```

- `apiBaseUrl`: `""` → relative same-origin `/api/v1` (dev proxy on `:5173`
  forwards to `http://127.0.0.1:8547`). Set to an origin/path prefix when
  serving behind a reverse proxy.
- `rpcUrl`: JSON-RPC endpoint for `sc_getTip`/`sc_getWitness`. `null` means the
  witness surfaces are explicitly `unavailable`, never fabricated. Cross-origin
  POST to the RPC listener is blocked (no CORS there) — an operator reverse
  proxy must put both listeners under one origin.
- Build-time fallbacks: `VITE_EXPLORER_API_URL`, `VITE_RPC_URL`.

Both backend listeners bind loopback only; public exposure is an operator
concern (`docs/spec/rpc_api.md` §7, `explorer_api.md` §3). The explorer's CORS
allowlist defaults to empty — set `[explorer] allowed_origins` for a separate
dev origin.

## 4. Design system, i18n, a11y

- Tokens: `assets/design/tokens.toml` → `tools/web-kit/gen_tokens.py` →
  `tools/web-kit/tokens.css` (7×11 shades, spacing, typography, radius, shadow,
  semantic roles; light + dark). Since `S4-ui-P04` the same TOML also generates
  `crates/strangecoin-ui/src/tokens_generated.rs` for egui. `--check` verifies
  byte-identical regeneration and WCAG AA ≥4.5:1 (both themes, 20 pairs incl.
  status/danger/info; the unified egui+web gate is `tests/token_contrast.rs`).
- i18n: `src/i18n/{en,ru,zh}.json`, 139 keys each, generated from
  `assets/design/i18n/{en,ru,zh}/explorer.ftl` + `key_map.toml` by
  `tools/web-kit/gen_i18n.py --check`; `tests/i18n.test.ts` enforces 100% key
  parity and non-empty values. English is the fallback.
- A11y: 2px focus ring, 44px minimum targets, `aria-label` on search/tables/
  pagination, skip link, semantic headings. `tests/a11y.test.tsx` runs
  axe-core 4.9.1 against all six pages (0 critical violations). `color-contrast`
  is disabled in jsdom (no layout); contrast is gated by the token checker.
  `prefers-reduced-motion` is honoured.
- Responsive / PWA (`S5-ui-P03`, ADR-0033): mobile breakpoints
  (`max-width: 720px`, `max-width: 480px`), safe-area viewport handling, 44 px
  touch targets (`--sc-target-min`), horizontally scrollable `.table-wrap`, and
  `public/explorer-manifest.webmanifest` generated from
  `assets/design/tokens.toml` by `tools/web-kit/gen_pwa.py --check`.
  `tests/responsive.test.ts` asserts the viewport/manifest/CSS contracts
  (jsdom has no layout — see §9 item 9).

## 5. Determinism

Page output is a pure function of API responses, locale and theme: no
`Date.now()`, `Math.random()` or wall-clock fields. Pagination is cursor-based
with a deterministic previous-cursor stack. Golden fixtures are recorded
S4-core-P05 shapes from `crates/strangecoin-api/tests/explorer_rest.rs`; six
page snapshots are committed under `tests/__snapshots__/`.

## 6. Honesty markers (never fabricated)

| Surface | Marker | Reason |
|---|---|---|
| Overview difficulty / emission / peers | `unavailable` | Not exposed by explorer or `sc_*`; `difficulty` is `null` even in `eth_getBlockBy*` |
| Tx receipt | `tx.receiptUnavailable` | Receipts are tip-only (ADR-0024) |
| Tx events | `tx.eventsTipOnly` | `/api/v1/events` has no txid filter; tip-only client-side filter |
| Tx witness | `tx.witnessUnavailable` | No RPC URL configured |
| Address history | `address.indexUnavailable`, `scan.truncated` | No address index until S4-core-P07 adapter; bounded scan |
| Contract ABI / source verification | `contract.abiUnavailable`, `contract.verifyUnavailable` | Tooling-side, not persisted |
| Health version | labelled «API version» | It is the `strangecoin-api` crate version, not the node version |

## 7. Build, test, publish

Local (Node 22.23.5 / npm 10.9.9):

```bash
python tools/web-kit/gen_tokens.py --check
cd tools/explorer/web
npm ci
npm run build     # tsc --noEmit + vite build
npm test          # client + i18n + golden + six-page HTTP smoke + snapshots
npm run axe       # six pages, 0 critical axe violations
npm audit --audit-level=high
```

CI: `.github/workflows/ci.yml` job `web-ui` executes the same checks and uploads
`dist/` as the `strangecoin-explorer-web` artifact. `S4-ui-P03` closed the
deferral: `pages.yml` now stages this SPA under `/explorer/` together with the
generated docs site at `/`, the console at `/console/` and the faucet at
`/faucet/` in one Pages deployment (ADR-0036 Amendment B).

Dev server: `npm run dev` at `http://127.0.0.1:5173` with the `/api` proxy. A
live node needs `--features explorer` and `[explorer] enabled = true`.
`sc devnet start` runs only JSON-RPC (`:8545`/`:8546`) by default — the
six-page smoke uses recorded S4-core-P05 responses over real HTTP. With a
`--features explorer` binary, `sc devnet start --explorer-port <port>` also
serves the explorer listener from the same facade. The opt-in browser harness
(`STRANGECOIN_WEB_E2E=1`; `MODE=recorded|devnet`) runs three Chromium smoke
scenarios against the built SPA; it is not a default gate. Full setup and the
honest scope of each mode: `tools/explorer/web/README.md` (ADR-0036
Amendment C).

## 8. Verification evidence (2026-12-06, local host)

| Check | Result |
|---|---|
| `python tools/web-kit/gen_tokens.py --check` | 12/12 semantic contrast pairs ≥ AA, CSS byte-identical |
| `npm run build` | green; `dist/assets/index-*.js` 81.12 kB (26.07 kB gzip), CSS 10.39 kB |
| `npm test` | 21/21 (5 files), three consecutive runs; 6 deterministic snapshots; 0 unhandled errors |
| `npm run axe` | 6 pages, 0 critical violations |
| `npm ci --dry-run` / `npm audit --audit-level=high` | lockfile consistent, 0 vulnerabilities |
| `cargo test -p strangecoin-api --features explorer --test explorer_rest --test explorer_openapi_sync` | 6/6 backend regression green; `cargo fmt --all -- --check` + `git diff --check` clean |
| CI job `web-ui` | CI-only; run outcome not visible from the dev host |
| `npm run test:e2e` without `STRANGECOIN_WEB_E2E` | skip line, exit 0 (opt-in gate) |
| `npm run build && STRANGECOIN_WEB_E2E=1 npm run test:e2e` (`MODE=recorded`) | 3/3 Chromium scenarios green locally (portable Node 22.23.5 + pinned Chromium; dev-dep `@playwright/test =1.66.0`) |
| Same with `MODE=devnet` + `STRANGECOIN_BIN` (`--features explorer`) | 3/3 green locally against a real devnet explorer listener; CI job `web-e2e` outcome remains CI-only |

## 9. FBP / deviations

1. Devnet starts the explorer listener only with the explicit opt-in `--explorer-port` flag on an `--features explorer` binary; the default six-page smoke uses recorded responses, not a live devnet. The browser harness's `recorded` mode is a browser smoke, never backend e2e.
2. `0x` block-hash prefix stripped in the SPA (backend/facade mismatch out of scope).
3. Hash routing (`#/…`) for static hosting without rewrites.
4. Dual token source (`tokens.rs` + `assets/design/tokens.toml`) until S4-ui-P04 — closed: `tokens.rs` now consumes generated data from the single TOML source; web JSON catalogs likewise generate from `assets/design/i18n/*.ftl`.
5. Artifact-only publication here; Pages deployment in S4-ui-P03.
6. The browser harness exposed a real bug invisible to jsdom: `ExplorerClient`
   defaulted `fetchImpl` to an unbound `fetch`, which throws "Illegal
   invocation" in Chromium. It is now bound to `globalThis` (BF-S4-P06); the
   same fix was applied to the agent console client.
6. Block summary resolved via `/search` + `/blocks?cursor=<height>`: there is no
   single-block summary endpoint in S4-core-P05.
7. `color-contrast` axe rule disabled in jsdom (no layout); contrast gate is pure
   Python over the token values (same 4.5:1 threshold as `accessibility.rs`).
8. npm/Node toolchain installed as a portable Node 22 (winget MSI required UAC
   and was refused); CI pins `22.23.5`, exact package versions + lockfile.
9. `S5-ui-P03` (ADR-0033 PWA-first): `tests/responsive.test.ts` checks CSS/HTML/
   manifest contracts in jsdom, not real mobile layout or touch gestures
   (manual PR review); no service worker/offline cache and SVG-only PWA icons
   (installability is partial), no native mobile wrapper in Stage 5.
