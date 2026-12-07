# ADR-0036: Web UI Stack (Explorer SPA)

## Status

Accepted (2026-12-06) — `S4-ui-P01` (`analytics/prompt-stage4.md` §S4-ui-P01).
This ADR is the hard gate for the web track: no `tools/explorer/web/` code may
land before this decision. Number 0036 has planning claims in
`analytics/BACKLOG.md` §5 (egui a11y-migration candidate) and
`analytics/ROADMAP.md` Stage 6 (bug-bounty scope); no ADR file existed for
either, so the number is used here per `prompt-stage4.md:105-110` with the
renumbering precedent available if a competing ADR lands first.

**Amendment A (2026-12-07, `[S4-ui-P02]`)** — the stack is reused by a second
SPA, `tools/agent-console/`, and the shared primitives move to
`tools/web-kit/ts/` (see ADR-0031 Amendment F). One exact-pinned npm dependency
is added for the playground's in-browser `agent_getSession` challenge signing:
`@noble/curves =2.4.0` (secp256k1 + deterministic RFC 6979) and its transitive
`@noble/hashes =2.4.0` (blake3 for the bearer-token signature), both fixed in
`tools/agent-console/package.json`/`package-lock.json`; upgrades need this
amendment. The browser signature is pinned against Rust-generated vectors in
`tests/agent_console_e2e.rs` → `tools/agent-console/tests/fixtures/`.
Alternative considered: asking the operator to paste a bearer token — rejected
as the sole path because it hides session expiry and encourages key sharing; a
paste field remains available for read-only methods. The token always stays in
memory; no browser storage, config file or logged value contains it.

**Amendment B (2026-12-07, `[S4-ui-P03]`)** — the same pinned stack is reused by
a third SPA, `tools/faucet/web/` (no new npm pins; exact pins of Amendment A and
the base ADR are inherited). Three decisions fixed before code:

1. **Documentation generator = mdBook 0.4.52** (already pinned in
   `.github/workflows/pages.yml` via `cargo install`). Zola was considered and
   rejected: it would replace a working deploy pipeline for native i18n that
   the generator handles explicitly. A deterministic stdlib-only Python
   generator (`docs-site/generate.py`) emits `SUMMARY.md`, the ADR/SCIP indexes,
   API reference tables and the version banner from repository sources; output
   is gitignored (`docs-site/src/`, `docs-site/book/`). `docs-site/check_links.py`
   validates relative links and `docs-site/check_snippets.py` proves the
   Agent-quickstart `mcp.json` is byte-identical to
   `docs/agents/cookbook.md:15-24` and `McpCatalog.tsx`.
2. **One GitHub Pages deployment.** The mdBook output stays at `/`; the three
   static SPAs are copied under `/explorer/`, `/console/` and `/faucet/` into
   the *same* `upload-pages-artifact` payload. This supersedes the original
   "SPA publication deferred" note (`ADR:121-123`, `ADR:148-149`): the deferral
   existed only to avoid two deployments to one Pages site; a single staged
   artifact removes that reason. `pages.yml` therefore gains a Node 22.23.5
   setup and builds all three SPAs; `ci.yml` keeps artifact-only jobs for PRs.
   The original `GITHUB-P09` comment in `pages.yml` ("ADR-only changes must NOT
   trigger Pages") is superseded: ADR changes now legitimately rebuild the
   generated ADR index, so `docs/ADR/**` is added to the path filter.
3. **Faucet captcha is a provider-agnostic seam.** The backend (`src/faucet/`)
   has no challenge endpoint and verifies tokens against a loopback-only
   siteverify service; in devnet `captcha_required=false`. The SPA hides the
   widget when `/status` reports `captcha_required=false`; when captcha is
   required without a configured site key it renders an honest
   "captcha unavailable — contact the operator" state, never a fabricated
   token. A Turnstile site key can be injected via `faucet-config.json`; the
   external script is loaded only with a configured key, so no live provider is
   contacted in CI/tests (FBP).

i18n scope is explicit: the SPA has full en/ru/zh parity; the docs site is
EN-primary with ru/zh only for Getting started and Agent quickstart, marked as
a partial translation in the page banner (no promise of 100%).

## Context

`docs/ADR/0031-professional-ui-replacement.md` retained eframe/egui for the
desktop node and explicitly rejected Tauri+Web for Stage 4 (webview dependency,
Rust↔JS IPC, reproducible-build/SLSA rework). That decision does **not** cover
the separate web products called for in `analytics/BACKLOG.md` §2 and
`analytics/ROADMAP.md` «Этап 4»: a block explorer, an agent console, a faucet
UI and generated docs. `S4-core-P05` already ships a read-only REST backend
(`docs/spec/explorer_api.yaml`, `crates/strangecoin-api/src/explorer/`) and
`S4-core-P07` an indexer/GraphQL service; the missing layer is a professional
browser-facing SPA.

Forces in tension:

1. **Professional UI vs. supply chain.** A component ecosystem accelerates
   a11y and i18n work but adds transitive dependencies to the build, which is
   a release/reproducibility concern for this project.
2. **SPA vs. static hosting.** The result must be publishable as a static
   artifact (CI → artifact / Pages), so server-side routing rewrites cannot be
   assumed.
3. **Rich pages vs. honest data.** The explorer backend deliberately reports
   unavailable data (`receipt_available`, `historical_available`,
   `address_index_available`, `abi_available`, `verification_available`); no
   frontend surface may invent values (honesty rule, `prompt-stage4.md:128-130`).
4. **Locally verifiable vs. CI-only.** The developer host had no Node.js;
   npm-derived evidence is CI-generated unless a local toolchain is present.

## Decision

### Framework: SolidJS + Vite + TypeScript

| Criterion | SolidJS + Vite (chosen) | React + Vite | htmx + templates |
|---|---|---|---|
| Bundle size / runtime | No virtual DOM, compiled fine-grained reactivity, smallest runtime of the three | Larger runtime + reconciliation | Smallest, but full page swaps and no SPA state model |
| A11y infrastructure | Native HTML semantics; axe-core is framework-agnostic; no wrapper needed to hide ARIA mistakes | Mature ecosystem, but more wrapper components | Server-rendered semantics okay, focus management after swap is manual |
| i18n | Plain TS dictionaries, deterministic key-parity check | Same | Same |
| Maintainability / supply chain | ~1 UI runtime dep + Vite toolchain; fewest transitive packages | Largest dependency tree | Fewest deps, but the 6-page interactive spec (cursor pagination, filters, witness viewer) fights the model |

SolidJS + Vite + TypeScript is adopted. Routing uses `@solidjs/router` in
**hash mode** so a static artifact works on GitHub Pages without server
rewrites (deviation recorded below). The API base is runtime-configurable; no
origin or port is hardcoded in source.

### Pin policy for npm dependencies

- `package.json` uses exact versions (no `^`/`~`); `package-lock.json` is
  committed and `npm ci` is used in CI and locally.
- `actions/setup-node` in CI pins Node `22.x` (local toolchain: Node `v22.23.5`,
  npm `10.9.9`, portable install — no system-wide MSI).
- `npm audit --audit-level=high` and `npm ls` run in CI; Dependabot-style
  major/minor upgrades require an ADR amendment (same rule as the Rust pin
  policy in `AGENTS.md` §Stage 4 Pin Policy).
- `axe-core` is pinned to `4.9.1` — the same version and SHA-256
  (`182a40dc5d8207e626c09861ad65027d45e85e3a56d01045d068e2e88ee432ea`) as the
  vendored copy in `crates/strangecoin-ui/vendor/axe.min.js`.

### Design tokens

`assets/design/tokens.toml` is the web source of truth (7 hues × 11 shades,
spacing, typography, radius, shadow) transcribed from
`crates/strangecoin-ui/src/tokens.rs` and `docs/spec/ui_professional.md`.
`tools/web-kit/gen_tokens.py` generates `tools/web-kit/tokens.css` as CSS
variables (light/dark) deterministically; generation is byte-identical on
repeat. Until `S4-ui-P04`, egui still reads `tokens.rs` — a temporary dual
source (deviation below). Contrast gate: ≥4.5:1 normal text / ≥3:1 large text,
the same thresholds as `crates/strangecoin-ui/src/accessibility.rs`.

### Data contract and honesty

The SPA consumes only `S4-core-P05`'s eight GET routes. Overview reads
`GET /health` (tip, chain_id); if an RPC base URL is configured it may also
call `sc_getTip` (JSON-RPC on `:8545`) and `sc_getWitness` for the tx-page
witness viewer. No CORS is configured on the RPC listener, so production use
requires an operator reverse proxy putting both listeners under one origin;
the SPA documents this and never relies on cross-origin POST being permitted.

Missing data is rendered as explicit `unavailable` badges, never fabricated:

- `difficulty`, `emission`, `peers` — absent from explorer and `sc_*` surfaces
  (`difficulty` is `null` even in `eth_getBlockBy*`, `docs/spec/rpc_api.md:244`).
- `receipt_available=false`, `historical_available=false`,
  `address_index_available=false`, `abi_available=false`,
  `verification_available=false` — surfaced directly in the relevant pages.
- Per-transaction events are a tip-only client-side filter of `/api/v1/events`
  (that endpoint has no txid filter), marked as tip-only.
- Source verification and ABI are tooling-side and unpersisted
  (`explorer_api.md` §6).

### Testing and CI

Vitest component/golden tests, deterministic i18n key-parity, snapshot tests
for the six pages, and a jsdom + axe-core 4.9.1 gate (0 critical violations)
run in CI. A new `web-ui` job in `.github/workflows/ci.yml` runs
`npm ci` → `npm run build` → `npm test` → axe gate → `npm audit --audit-level=high`
and uploads the static artifact. `pages.yml` keeps publishing the mdBook in
this prompt; SPA deployment under a path is deferred to `S4-ui-P03` to avoid
two deployments to the same Pages site.

Determinism: page output is a pure function of recorded API responses and the
selected locale/theme; no `Date.now()`, `Math.random()` or network jitter in
render paths. Golden fixtures mirror the real API shapes in
`crates/strangecoin-api/src/explorer/types.rs`.

## Consequences

### Deviations (FBP, recorded explicitly)

1. `sc devnet start` runs only the JSON-RPC listener (`:8545`/`:8546`) and does
   not start `ExplorerServer`; there is no single-process «devnet + explorer»
   smoke. The six-page smoke runs against recorded S4-core-P05 responses plus
   the in-process `ExplorerServer` tests (`explorer_rest.rs`); a live-browser
   Playwright e2e is opt-in (`STRANGECOIN_WEB_E2E=1`), not a default gate.
2. `GET /api/v1/search` emits `0x`-prefixed block-hash deep links, but
   `BlockchainFacade::block_by_hash` does not strip `0x`; the SPA strips it
   before hash-based calls. The backend divergence itself is out of scope.
3. Hash routing instead of clean paths: required for static gh-pages hosting
   without rewrites; deep links use `#/tx/0x…` form.
4. Dual token source (`tokens.rs` + `assets/design/tokens.toml`) until
   `S4-ui-P04` unifies them.
5. `GET /health.version` is the API crate version, not the node version; the
   overview labels it accordingly.
6. Pages built and uploaded as CI artifacts here; actual Pages publication is
   `S4-ui-P03` scope.
7. npm evidence is local only when the portable Node toolchain is present on
   the host; otherwise it is CI-only and must be labelled as such
   (precedent: `AI-P05` TypeScript SDK test).

### Non-goals

No consensus changes, no backend endpoint changes, no modification of the
desktop egui UI (`ADR-0031` remains authoritative there). `S4-ui-P03` (faucet/docs
web) and `S4-ui-P04` (token unification) consume this stack later.
**Amendment A qualification:** `S4-ui-P02` added read-only indexer GraphQL
projections (ADR-0024 Amendment C) but no consensus change and no egui UI
change; the ADR's original "no backend endpoint changes" non-goal is scoped to
`S4-ui-P01` and is explicitly superseded for the agent console.

## References

- `analytics/prompt-stage4.md` §S4-ui-P01 (561–586) and §3 gate 2 (185)
- `docs/spec/explorer_api.yaml`, `docs/spec/explorer_api.md` (S4-core-P05)
- `docs/ADR/0031-professional-ui-replacement.md` (design system, data honesty)
- `docs/spec/ui_professional.md` (token tables, contrast thresholds)
- `docs/spec/rpc_api.md` (`sc_*` methods, loopback + reverse proxy notes)
