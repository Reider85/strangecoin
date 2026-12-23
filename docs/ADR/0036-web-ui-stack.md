# ADR-0036: Web UI Stack (Explorer SPA)

## Status

Accepted (2026-12-06) — `S4-ui-P01` (`analytics/prompt-stage4.md` §S4-ui-P01).
This ADR is the hard gate for the web track: no `tools/explorer/web/` code may
land before this decision. Number 0036 has planning claims in
`analytics/BACKLOG.md` §5 (egui a11y-migration candidate) and
`analytics/ROADMAP.md` Stage 6 (bug-bounty scope); no ADR file existed for
either, so the number is used here per `prompt-stage4.md:105-110` with the
renumbering precedent available if a competing ADR lands first.

**Process note (BF-S4-P09):** the base ADR was accepted in the same atomic commit as the explorer SPA code (`0b882de`) — the decisions were settled before implementation, but the formal «ADR before code» gate was not satisfied as a separate commit (see `analytics/retro-stage4.md`). Amendment C (`eac2cc8`) is the compliant counterexample: it precedes the BF-S4-P06 code (`e15814c`).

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
the base ADR are inherited). Three decisions fixed before implementation, but recorded in the same atomic commit as the faucet/docs-site code (`2752056`) — BF-S4-P09 process correction, see `analytics/retro-stage4.md`:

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

**Amendment D (2026-12-21) — GitHub Pages landing page.** A static marketing
landing page is added under `docs-site/landing/` and becomes the Pages root
(`https://reider85.github.io/strangecoin/`); the mdBook documentation moves to
`/docs/`, while `/explorer/`, `/console/` and `/faucet/` keep their paths. The
landing is plain semantic HTML/CSS/JS with no new npm or Rust dependencies and
consumes the same generated `tools/web-kit/tokens.css` design tokens as the
SPAs. The layout decision supersedes Amendment B item 2 ("mdBook stays at `/`")
for conversion reasons: a documentation index is not the right first screen for
visitors arriving from GitHub/HN/Reddit, and the repo's GitHub Pages strategy
(`analytics/GITHUB.md` P4) requires a landing page with a prominent Star CTA.
One Pages artifact is retained. `docs-site/check_landing.py` (stdlib,
deterministic) gates relative paths, required CTAs, SEO/OG/Twitter metadata and
a real 1280×640 PNG social preview (`assets/social-preview.png` was a text
placeholder). The live star counter is progressive enhancement over the public
GitHub API with a static fallback; no fabricated metrics and no automated
starring are introduced, and the testnet-only disclaimer stays visible.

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

`assets/design/tokens.toml` is the single source of truth for both platforms
(7 hues × 11 shades, spacing, typography, radius, shadow, semantic roles,
`[a11y]` thresholds) — S4-ui-P04 closed the temporary dual source.
`tools/web-kit/gen_tokens.py` deterministically generates both
`tools/web-kit/tokens.css` (CSS variables, light/dark) and
`crates/strangecoin-ui/src/tokens_generated.rs` (egui data); both outputs are
byte-identical on repeat and `--check` fails on staleness. Semantic role names
are shared (`--sc-<role>` ↔ `DesignTokens::semantic(role, is_dark)`). The unified
contrast gate reads the TOML and checks both renderers. Thresholds:
≥4.5:1 normal text / ≥3:1 large text.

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
   `S4-ui-P04` unifies them — **closed by Amendment B**: `tokens.rs` now holds
   only types/accessors and consumes generated `tokens_generated.rs`.
5. `GET /health.version` is the API crate version, not the node version; the
   overview labels it accordingly.
6. Pages built and uploaded as CI artifacts here; actual Pages publication is
   `S4-ui-P03` scope.
7. npm evidence is local only when the portable Node toolchain is present on
   the host; otherwise it is CI-only and must be labelled as such
   (precedent: `AI-P05` TypeScript SDK test).

### Non-goals

No consensus changes, no backend endpoint changes. `S4-ui-P03` (faucet/docs
web) consumed this stack; `S4-ui-P04` unified the desktop egui design system
with it through generated shared data (ADR-0031 Amendment G) without changing
egui's backend or the desktop/web product boundaries.
**Amendment A qualification:** `S4-ui-P02` added read-only indexer GraphQL
projections (ADR-0024 Amendment C) but no consensus change and no egui UI
change; the ADR's original "no backend endpoint changes" non-goal is scoped to
`S4-ui-P01` and is explicitly superseded for the agent console.

**Amendment B (2026-12-07, `[S4-ui-P04]`) — single design-system source.**
Deviation 4 is closed: `assets/design/tokens.toml` gained semantic role tables
(`bg`, `surface`, `fg`, `muted`, `border`, `primary`, `primary-fg`, status/danger
and info roles, `version = 2`), and `tools/web-kit/gen_tokens.py` now emits
both CSS and `crates/strangecoin-ui/src/tokens_generated.rs`. Web and egui
resolve the same semantic names; `theme.rs`/`focus.rs`/`accessibility.rs` no
longer hardcode token values. i18n likewise moved to a single source,
`assets/design/i18n/{en,ru,zh}/{ui,explorer,console,faucet}.ftl` plus
`key_map.toml`: `tools/web-kit/gen_i18n.py` regenerates the existing egui
`.ftl` catalogs and all three SPAs' JSON catalogs byte-identically, so no
call sites or golden snapshots changed. New CI gates: `design-system` job
(`gen_tokens.py --check`, `gen_i18n.py --check`, duplicate-literal grep) and
explicit `npm run i18n:check` per SPA. The unified AA test lives in
`crates/strangecoin-ui/tests/token_contrast.rs`; codegen stability in
`tests/token_codegen.rs`. `check_token_duplicates.py` also fails on undefined
`var(--sc-*)` references (the agent console's previous undefined variables are
now generated roles). Syntax-highlighting and chart palettes remain documented
non-token exceptions (allowlist in `check_token_duplicates.py`).

**Amendment C (2026-12-11, `[BF-S4-P06]`) — opt-in browser e2e harness.**
Deviation 1 claimed a live-browser Playwright e2e gated by
`STRANGECOIN_WEB_E2E=1` and documented in `tools/explorer/web/README.md`, but no
harness, env var or README section existed. The claim is now made true by a
dev-only, opt-in harness; decisions fixed before code:

1. **Exact pin `@playwright/test =1.66.0`** (resolved 2026-12-11 with
   `npm view`, `engines: node >=20`, satisfied by the pinned portable Node
   22.23.5). Dev dependency in `tools/explorer/web/package.json` with a
   committed `package-lock.json`; no production dependency. Browser binaries
   are never committed and are installed only by CI/`npx playwright install`.
   An upgrade needs this amendment (same rule as the base ADR's pins).
2. **Two explicit modes.** `STRANGECOIN_WEB_E2E` unset/≠`1` → skip with a
   printed reason (precedent: `tests/mcp_server.rs` env gate). With `=1`,
   `STRANGECOIN_WEB_E2E_MODE=recorded` (default) runs three smoke scenarios in
   a real Chromium against the built SPA with responses fulfilled from the
   existing `tools/explorer/web/tests/fixtures.ts`; this is a *browser smoke*,
   not backend e2e. `=devnet` requires `STRANGECOIN_BIN` (built with
   `--features explorer`) and a new opt-in `sc devnet start --explorer-port`
   flag that serves the explorer from the same `BlockchainFacade` as the RPC
   listener; the devnet mode is exercised in an opt-in CI job (`vars.WEB_E2E`)
   and is CI-only when browser binaries/the feature binary are unavailable on
   the dev host. No config keys are renamed and devnet's default behavior is
   unchanged.
3. **Honesty.** Both modes assert only fields actually returned by the backend;
   receipt/witness unavailability stays typed `Unavailable`. CI run outcomes
   are not observable from the dev host and are labelled CI-only, per ADR
   Deviation 7 and `docs/spec/faucet_web.md`.

**Amendment D (2026-12-21) — GitHub Pages landing page.**

1. **Static landing, no new toolchain.** `docs-site/landing/` holds committed
   `index.html`, `landing.css`, `landing.js`, `favicon.svg`, `robots.txt` and
   `sitemap.xml`. It is not generated by `docs-site/generate.py` (the docs tree
   stays byte-deterministic) and adds no npm/Rust dependency; styles consume
   `tools/web-kit/tokens.css` generated from `assets/design/tokens.toml`.
2. **New URL layout (supersedes Amendment B item 2).** One Pages artifact:
   landing at `/strangecoin/`, mdBook at `/strangecoin/docs/` (book.toml
   `site-url = "/strangecoin/docs/"`), SPAs unchanged at `/explorer/`,
   `/console/`, `/faucet/`. Repository assets used by the landing
   (`strangecoin-demo.gif`, `strangecoin-demo.mp4`, `architecture.png`,
   `social-preview.png`) and `tokens.css` are staged under `/assets/`.
3. **Conversion surface.** Hero with primary "Star on GitHub" CTA, live star
   count (GitHub REST API with static fallback), demo GIF/video, feature grid,
   "Why star" reasons, quickstart commands, links to docs/explorer/console/
   faucet/Discussions/Releases, Open Graph/Twitter cards, canonical URL and
   JSON-LD. Honesty rules apply: figures come from repository sources or the
   GitHub API, never fabricated; no automated starring, bots or star-for-star
   schemes.
4. **Gates.** `docs-site/check_landing.py` validates the landing tree offline
   (required files, relative href/src resolution against repository sources,
   star CTA URLs, OG/Twitter/canonical tags, PNG magic bytes and 1280×640
   dimensions for `assets/social-preview.png`). It runs in `ci.yml`
   `source-gates` and in `pages.yml` before mdBook build.
5. **Social preview asset.** `assets/social-preview.png` was a 2 KB text
   placeholder; it is replaced by a real 1280×640 PNG used as `og:image`.

**Amendment E (2026-12-22, `[CI]`) — transitive `parse5` security override.**
All three SPAs fail `npm audit --audit-level=high` because
`babel-plugin-jsx-dom-expressions 0.40.14` (via `vite-plugin-solid =2.11.17`)
pins `parse5: ^7.1.2` and locked `7.3.0`, which is affected by
`GHSA-wp8c-jm64-5g84` / `CVE-2026-133245` (high; affected `>=7.0.0, <8.1.1`).
Upstream `babel-plugin-jsx-dom-expressions` still declares `^7.1.2`, so no
semver-compatible patch exists; `parse5 8.1.1` is the only fixed release.

1. **Decision:** add `"overrides": { "parse5": "8.1.1" }` to
   `tools/{agent-console,explorer/web,faucet/web}/package.json` and regenerate
   the three committed `package-lock.json` files. This pins a *transitive*
   build-time (dev) dependency to an exact patched version; all direct exact
   pins of the base ADR and Amendments A/C are unchanged. Bumping
   `vite-plugin-solid` or `babel-preset-solid` instead would change direct pins
   without providing a fixed `parse5` 7.x.
2. **Compatibility / FBP:** `parse5 8.1.1` is ESM-only
   (`"type": "module"`), while `babel-plugin-jsx-dom-expressions` calls
   `require("parse5")` for `parse`/`parseFragment`/`serialize`. `require(ESM)`
   is enabled by default on the pinned Node `22.23.5` (`>=22.12`), and the
   three symbols remain exported; the SPA build must be verified locally after
   regeneration. The `npm audit --audit-level=high` gate stays strict (no
   `--omit=dev` relaxation).

**Amendment F (2026-12-22, `[S5-ui-P01]`) — Fee market UX across egui + three SPAs.**
S5-core-P03 (ADR-0039 / SCIP-0003) activates a real EIP-1559 base fee and
burn/tip split at `consensus_version >= 2`. This amendment fixes the
deterministic fee-UX contract before any UI code lands:

1. **Deterministic fee presets (no prediction, no clock/RNG).** A shared pure
   function over the fee-history window (≤ `FEE_HISTORY_BLOCKS = 16` blocks)
   derives low/standard/high priority tips with `nearest_rank_percentile`
   p25/p50/p75 over the flattened `reward` rows, in exact parity with
   `eth_feeHistory` reward percentiles and `eth_maxPriorityFeePerGas` /
   `suggested_tip` (p50). `max_fee_per_gas = base_fee + tip`,
   `max_priority_fee_per_gas = tip`; before SCIP-3 activation all values are
   honestly `0` with `active=false` (never fabricated). The send form warns
   when the entered `max_fee` falls below the base fee or the tip exceeds
   `max_fee`, mirroring `validate_tx_fee_fields`.
2. **Four surfaces, one data contract.** egui wallet send/dashboard/tx-detail,
   explorer web (fee page, block gas used/target, tx burn/tip), agent console
   (activity fee fields, escrow inspector `fee_quote` from `ACP_NEGOTIATE`),
   faucet web (explicit fee-sponsorship hint). Burn/tip decomposition uses
   `decompose_fee(total_fees, base_fee, gas_used)` (invariant #20 by
   construction, ADR-0039 §4). Historical `gasUsedRatio` and burn totals are
   reservation-derived where historical receipts do not exist (ADR-0024);
   the tip block uses real receipts and both sources are flagged in the
   response.
3. **Design tokens / components.** New `fee-chart` and `gauge` components are
   implemented in `tools/web-kit/ts/ui.tsx` with `var(--sc-*)` variables only
   and in `crates/strangecoin-ui/src/components/` via `ThemeManager::colors()`
   / `DesignTokens::semantic()`. The `check_token_duplicates.py` allowlist is
   **not** extended (no manual palette exceptions). Any new semantic role is
   added to `assets/design/tokens.toml` and generated into both renderers by
   `gen_tokens.py --write`.
4. **i18n / a11y / tests.** 100% en/ru/zh key parity via `key_map.toml` +
   `gen_i18n.py --write`, unified WCAG AA contrast gate, axe 0 critical,
   `WidgetProbe` coverage for every new control, intentional snapshot diffs
   reviewed in the code commit, and preset ↔ `eth_feeHistory` parity test
   against a real devnet with SCIP-3 forced active.

**Amendment G (2026-12-23, `[S5-ui-P02]`) — AA UX across egui + explorer + console.**
S5-core-P05/P06 (ADR-0041 / SCIP-0006, ADR-0032) provide real `UserOperation`
admission/lifecycle events, EntryPoint `0x08`, paymaster quota/deposit and
`agent_sponsorTx`; pure `core::aa::{session_key_in_scope, social_recovery_approved}`
and the WAT examples `session_key_validator_wat` / `social_recovery_wat` define
session-key scope/TTL and guardian-threshold rules. There is **no** on-chain
session-key or guardian registry. This amendment fixes the UI data contract
before any UI code lands:

1. **Wallet-side `AaBackend` seam (headless core boundary).** `strangecoin-ui`
   gains `AaBackend` with `SessionKeyRecord`, `RecoveryState`,
   `UserOpLifecycleRow`, `PaymasterQuotaView` — pure height-derived types, no
   `strangecoin-core`/monolith dependency. The root in-process adapter
   (`src/api/mod.rs`) keeps wallet-side delegation/guardian state and executes
   real devnet contract calls/UserOps against the validator and recovery WAT
   modules; scope, block-height TTL (`valid_until_height`) and guardian
   signatures are validated by the pure `core::aa` helpers. Session keys are
   client-side delegations, not protocol state: when AA (SCIP-6) is inactive,
   no validator/recovery contract is deployed, or the wallet is locked, the
   backend fails closed with typed errors / `available=false` — never a
   fabricated "active session key" or "recovered owner".
2. **Live UserOp lifecycle + sponsor badge.** `NodeEvent::UserOpLifecycle`
   (`submitted→pooled→bundled→included/rejected`, height-keyed, no wall clock)
   feeds both the egui `AaBackend` digest (bounded, injected by
   `StranglerLauncher::drain_node_events`) and the explorer REST derived view
   (ADR-0024 Amendment G). `TxDetail.sponsor` and the explorer/console sponsor
   badge are derived strictly from real `paymaster_and_data` on EntryPoint
   bundles (`core::aa::decode_bundle` + `paymaster_address`); absent sponsor
   data means no badge, never a placeholder.
3. **Three surfaces, one data contract.** egui: session keys (create with
   `(target, method)` scope + height TTL, active list, revoke), social recovery
   wizard (guardians, threshold, approvals), settings paymaster quota/deposit;
   explorer web: `/userops`, `/userop/:hash` lifecycle, `/paymaster/:address`,
   sponsor badge in tx detail; agent console: Activity sponsor context +
   UserOp filter, Playground `submit_userop` (read-only by default, write only
   with an explicitly entered session bearer per S4-ui-P02 precedent).
4. **Design/i18n/a11y gates unchanged.** `check_token_duplicates.py` allowlist
   is not extended; new colors use `var(--sc-*)` / `ThemeManager::colors()`.
   100% en/ru/zh key parity via `key_map.toml` + `gen_i18n.py --write`, unified
   WCAG AA contrast gate, `WidgetProbe` coverage for every new control, axe
   0 critical, reviewed intentional `insta` snapshot diffs. No new npm pins.

## References

- `analytics/prompt-stage4.md` §S4-ui-P01 (561–586) and §3 gate 2 (185)
- `analytics/prompt-stage5.md` §S5-ui-P01 (506–530), §3 gate 4
- `docs/spec/explorer_api.yaml`, `docs/spec/explorer_api.md` (S4-core-P05)
- `docs/ADR/0031-professional-ui-replacement.md` (design system, data honesty)
- `docs/spec/ui_professional.md` (token tables, contrast thresholds)
- `docs/spec/rpc_api.md` (`sc_*` methods, loopback + reverse proxy notes)
