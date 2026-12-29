# Strangecoin Professional UI Spec

**Status:** Implemented (2026-12-07); design-system 2.0 closeout by `S4-ui-P04`
**Implementation prompts:** `analytics/prompt-stage3.md` §10 `UI-P01`..`UI-P05`, `analytics/prompt-stage4.md` §`S4-ui-P04`
**Authoritative ADR:** [ADR-0031](../ADR/0031-professional-ui-replacement.md)
**Related specs:** [agent_integration.md](agent_integration.md) (Agent Activity screen), [acp_messages.md](acp_messages.md) (Agent Activity content), [mcp_server.md](mcp_server.md) (Settings toggles)
**Invariants enforced:** #27 (Professional UI WCAG AA)
**Threat vectors mitigated:** V-47 (UI accessibility regression)
**Spec version:** 2.0

---

## 1. Overview

The current Strangecoin UI (`src/gui/`) is a demo-grade `eframe`/`egui 0.22`
immediate-mode GUI — a login screen + a single wallet view (address,
balance, recipient, amount, Send button). It is inadequate for daily node
operation and for monitoring agent activity.

This spec defines the **professional UI replacement** (ADR-0031): a new
crate `crates/strangecoin-ui/` with a hand-rolled design system, 14
reusable components, and 5 screens, retaining `eframe`/`egui` as the
render backend, with WCAG AA enforced by the deterministic pure-Rust CI gate
(vendored axe-core remains advisory), light/dark themes, and i18n (en/ru/zh)
via the `fluent` crate. Since `S4-ui-P04` the design tokens and i18n catalogs
are generated from shared sources also used by the three web SPAs.

The migration uses the **strangler pattern** (ARCHITECT.md §10.5): `src/gui/`
becomes a thin launcher delegating to `strangecoin_ui::App`. The headline
test `tests/two_clients.rs` remains green throughout the migration.

---

## 2. Design tokens (v2 pipeline)

```
assets/design/tokens.toml  (single source: 7×11 shades, spacing, typography,
                            radius, shadow, semantic roles, [a11y])
        ├── tools/web-kit/gen_tokens.py ──> tools/web-kit/tokens.css
        │                                   (CSS vars, light/dark)
        └── tools/web-kit/gen_tokens.py ──> crates/strangecoin-ui/src/
                                            tokens_generated.rs
                                            (egui data; tokens.rs = types only)
```

`python tools/web-kit/gen_tokens.py --check` fails if either generated artifact
is stale; `--write` regenerates both byte-identically. `tools/web-kit/check_token_duplicates.py`
fails on hand-duplicated color/scalar literals in production sources. Syntax
highlighting (`codeblock.rs`) and the computed chart palette (`chart.rs`) are
documented non-token allowlist exceptions.

### 2.1. Color palette and semantic roles

The authoritative 7 hues × 11 shades (50..950) live in `tokens.toml`; values
are no longer transcribed into this spec. Components must use semantic roles,
resolved identically on both platforms as `--sc-<role>` (CSS) and
`DesignTokens::semantic(role, is_dark)` (egui):

| Role | Light | Dark |
|------|-------|------|
| `bg` / `surface` / `surface-alt` | neutral-50 / neutral-50 / neutral-100 | neutral-950 / neutral-900 / neutral-800 |
| `fg` / `muted` / `border` | neutral-900 / neutral-600 / neutral-200 | neutral-50 / neutral-400 / neutral-700 |
| `primary` / `primary-fg` | primary-600 / `#ffffff` | primary-400 / neutral-950 |
| `success-fg` / `warning-fg` / `error-fg` | 700 / 800 / 700 | 300 / 300 / 300 |
| `danger` / `danger-fg` | error-600 / `#ffffff` | error-500 / neutral-950 |
| `info-fg` / `info-bg` | accent-700 / accent-50 | accent-300 / accent-950 |
| `success-bg` / `warning-bg` / `error-bg` | 50 / 50 / 50 | 950 / 950 / 950 |

**WCAG AA contrast:** `tests/token_contrast.rs` reads `tokens.toml` and checks
the same pairs for both renderers against `[a11y].contrast_normal` (4.5) and
`contrast_large` (3.0); `gen_tokens.py --check` applies the web half in CI.

### 2.2. Spacing scale

| Token | px |
|-------|-----|
| `xs` | 4 |
| `sm` | 8 |
| `md` | 12 |
| `base` | 16 |
| `lg` | 24 |
| `xl` | 32 |
| `2xl` | 48 |
| `3xl` | 64 |

### 2.3. Typography scale

| Token | size (px) | weight | line-height | font family |
|-------|-----------|--------|-------------|--------------|
| `xs` | 12 | 400 | 1.4 | Inter, system-ui, sans-serif |
| `sm` | 14 | 400 | 1.4 | Inter, system-ui, sans-serif |
| `base` | 16 | 400 | 1.5 | Inter, system-ui, sans-serif |
| `lg` | 18 | 500 | 1.4 | Inter, system-ui, sans-serif |
| `xl` | 20 | 600 | 1.3 | Inter, system-ui, sans-serif |
| `2xl` | 24 | 700 | 1.2 | Inter, system-ui, sans-serif |
| `display` | 32 | 700 | 1.1 | Inter, system-ui, sans-serif |
| `mono` | 14 | 400 | 1.5 | JetBrains Mono, Consolas, monospace |

Reference transcription of `tokens.toml`; edit the TOML, never this table.
`--sc-font-mono` aliases `--sc-font-mono-family` for web components.

### 2.4. Radius

| Token | px |
|-------|-----|
| `none` | 0 |
| `sm` | 4 |
| `md` | 8 |
| `lg` | 16 |
| `full` | 9999 |

### 2.5. Shadow

| Token | value |
|-------|-------|
| `none` | none |
| `sm` | `0 1px 2px 0 rgba(0,0,0,0.05)` |
| `md` | `0 4px 6px -1px rgba(0,0,0,0.1), 0 2px 4px -2px rgba(0,0,0,0.1)` |
| `lg` | `0 10px 15px -3px rgba(0,0,0,0.1), 0 4px 6px -4px rgba(0,0,0,0.1)` |

---

## 3. Themes

`Theme` enum in `crates/strangecoin-ui/src/theme.rs`:

```rust
enum Theme {
    Light,
    Dark,
    System,  // resolves via eframe::Visuals::dark() detection
}
```

`ThemeManager`:

- Reads `ui.theme` from `config.toml` (default: `system`).
- Resolves `System` to `Light` or `Dark` via `eframe::Visuals::dark()`
  detection.
- Persists user choice to `config.toml` on change.
- Applies theme to all components via design tokens (semantic roles swap
  between light/dark palettes). Status and surface roles use the same names
  as the web CSS variables; web products use system
  preference plus a toggle, egui uses `[ui] theme`.

**Config:**

```toml
[ui]
theme = "system"  # "light" | "dark" | "system"
locale = "en"     # "en" | "ru" | "zh" | "system"
```

---

## 4. i18n

`Localization` struct in `crates/strangecoin-ui/src/i18n.rs`, using the
`fluent` crate (L20n-style). Since `S4-ui-P04` the catalog keys come from
`assets/design/i18n/{en,ru,zh}/*.ftl` + `key_map.toml`;
`tools/web-kit/gen_i18n.py --check` enforces byte-identical generation of the
egui `.ftl` files and the explorer/console/faucet JSON catalogs with 100 %
en/ru/zh key parity in every product. Edit the source catalogs, not the
generated ones.

### 4.1. Locale files

`crates/strangecoin-ui/locales/{en,ru,zh}/main.ftl` — Fluent translation
files. Initial set: ≥100 strings covering all UI labels.

Example (`locales/en/main.ftl`):

```ftl
wallet-title = Wallet
wallet-send-tab = Send
wallet-history-tab = History
wallet-contracts-tab = Contracts
wallet-send-recipient = Recipient address
wallet-send-amount = Amount
wallet-send-fee = Fee
wallet-send-submit = Send
wallet-send-success = Transaction submitted: { $txid }
wallet-send-error-invalid-address = Invalid bech32 address
wallet-send-error-insufficient-balance = Insufficient balance
dashboard-title = Node Dashboard
dashboard-peers = Peers
dashboard-sync = Sync Status
dashboard-mempool = Mempool
dashboard-blocks = Recent Blocks
tx-detail-title = Transaction
tx-detail-receipt = Receipt
tx-detail-witness = Witness Proof
tx-detail-events = Events
agent-activity-title = Agent Activity
agent-activity-filter = Filter
settings-title = Settings
settings-network = Network
settings-peers = Peers
settings-keystore = Keystore
settings-config = Config
settings-mcp = MCP Server
settings-acp = ACP Transport
theme-light = Light
theme-dark = Dark
theme-system = System
```

### 4.2. Translation workflow

- Source strings authored in `en/main.ftl`.
- `ru/main.ftl` and `zh/main.ftl` translated by contributors.
- Missing translations fall back to `en` (documented in `Localization::tr`
  behavior; logs warning on first miss).
- **Glossary — `tip (fee)`**: miner/priority fee tip is zh «小费»
  («矿工小费» / «优先小费»), ru «награда майнера» / «приоритетная награда».
  Do **not** render a fee tip as zh «顶» or ru «вершина»: those denote the
  *chain tip* («链顶» / «вершина цепи»), e.g. `overview-tip = 链顶`.
  Applies to `wallet-send-tip`, `wallet-send-fee-warning-tip`,
  `tx-detail-fee-tip`, `tx-detail-fee-unavailable`, `fee-miner`, `tx-fee-tip`,
  `escrow-fee-tip`; zh usage is enforced by `gen_i18n.py --check` (BF-S5-005).
- PRs welcome; translations reviewed by maintainers.

---

## 5. Components (14)

Each component in `crates/strangecoin-ui/src/components/`:

| Component | File | Description |
|-----------|------|-------------|
| Button | `button.rs` | Variants: primary, secondary, ghost, danger; sizes: sm, md, lg |
| Input | `input.rs` | Text input with label, validation, error state; bech32 address input variant |
| Card | `card.rs` | Container with optional header/footer; shadow variants |
| Table | `table.rs` | Sortable columns, pagination, row click handler |
| Modal | `modal.rs` | Centered overlay; backdrop click + Esc to close |
| Drawer | `drawer.rs` | Side panel (left/right); used for filters |
| Toast | `toast.rs` | Success/error/warning/info notifications; auto-dismiss |
| Tabs | `tabs.rs` | Top tab bar; keyboard navigable (Left/Right arrows) |
| Breadcrumb | `breadcrumb.rs` | Navigation trail; click to navigate |
| Badge | `badge.rs` | Small status indicator (color-coded + text label) |
| Avatar | `avatar.rs` | Address identicon (generated from pubkey hash) |
| Stat | `stat.rs` | Large number display with label (e.g., "1,234 SC") |
| Chart | `chart.rs` | Sparkline / bar chart for balance history, block times |
| CodeBlock | `codeblock.rs` | Monospace block with copy button; for addresses, hashes, ABI JSON |

**All components:**

- Light/dark variants (auto-resolved via `ThemeManager`).
- Focus indicators (WCAG 2.4.7) — 2px `primary-500` outline on focus.
- Min touch target 44×44 px (WCAG 2.5.5).
- ARIA-like labels via `egui::Widget::id()` + accessibility metadata.
- i18n-aware (labels via `Localization::tr`).

---

## 6. Screens (5)

### 6.1. Wallet screen

**Tabs:** Send / History / Contracts

**Send tab:**

- Recipient input (bech32 validation, `Input` component).
- Amount input (SC + atomic units).
- Fee input (default = estimate from `agent_estimateTaskCost`, AI-P04).
- Submit button (calls `eth_sendTransaction` or `agent_signAndSubmitBatch`
  for batch sends).
- Success/error toast.

**History tab:**

- Table of recent txs (columns: txid, type, from, to, amount, fee, status,
  block height).
- Filter (sent/received/failed).
- Pagination (50 per page).
- Click row → navigates to Transaction Detail screen (UI-P04).

**Contracts tab:**

- List of deployed contracts (address, name, ABI).
- Click → call interface:
  - Method selector dropdown.
  - Args inputs (typed per ABI).
  - "Read" button (calls `eth_call`, displays result).
  - "Write" button (calls `eth_sendTransaction`).
- ABI viewer (CodeBlock component, JSON).

### 6.2. Node Dashboard screen

**Panels:** Peers / Sync / Mempool / Blocks

**Peers panel:**

- Table (peer_id, addr, latency EWMA, score, direction, capabilities).
- Color-coded score: green (>0.5), yellow (0.2-0.5), red (<0.2) — Stage 2
  peer scoring bands (ADR-0022).
- **WCAG 1.4.1:** color is not the only indicator — text label
  ("healthy" / "warning" / "banned") accompanies the color.
- Live updates via `NodeEvent` bus (Stage 1, ADR-0009).

**Sync panel:**

- Current height, tip height, sync %.
- Headers queue depth, blocks queue depth.
- Sync engine state (idle / headers-first / blocks / catch-up).

**Mempool panel:**

- Tx count, total fee (sum).
- Top-10-by-fee table (txid, sender, receiver, amount, fee, gas).
- RBF conflicts highlighted (badge).

**Blocks panel:**

- Recent 10 blocks (height, hash, tx count, gas used, miner, timestamp).
- Click → block detail modal (header + tx list).

### 6.3. Transaction Detail screen

**Panels:** Overview / Receipt / Witness / Events

Takes `txid` parameter (navigated from Wallet History row click).

**Overview panel:**

- txid (CodeBlock, copy button).
- Type (transfer / call / create).
- From, to, amount, fee, gas used.
- Status (success / fail).
- Block height, timestamp.

**Receipt panel:**

- Status (success / fail with revert reason).
- Gas used, gas limit.
- Logs (decoded ABI events).

**Witness panel:**

- `StateWitness` wire proof (Stage 3 S3-P11 deliverable).
- Account proof: Merkle path to `state_root`.
- Contract storage proof: Merkle path to `contract_storage_root`.
- "Verify" button — calls `verify_block_stateless` (Stage 1 + Stage 3 wire)
  client-side; displays "verified ✓" or "verification failed ✗".

**Events panel:**

- Decoded event logs (using ABI from indexer).

### 6.4. Agent Activity screen

**Panels:** Feed + Filter sidebar

**Feed:**

- Chronological list of (timestamp, agent_address, event_type, details).
- Event types:
  - `ACP_NEGOTIATE` (incoming/outgoing)
  - `ACP_TASK` (assigned/received)
  - `ACP_SETTLE` (released/received)
  - `ACP_REVOKE` (refunded/refunded-by)
  - `batched_tx` (submitted, with N txids)
  - `sponsor_tx` (live since S5-core-P06 / ADR-0032; deterministic txid)
  - `transfer` (sent/received)
- Click → tx detail (UI-P04) or ACP message detail modal (negotiate/task/
  settle/revoke with all fields).

**Filter sidebar:**

- Filter by agent_address.
- Filter by event_type (multi-select).
- Filter by time range (from/to).

**Data source:** `agent_getActivity` JSON-RPC method (AI-P04), which
delegates to Stage 4 indexer.

### 6.5. Settings screen

**Sub-screens:** Network / Peers / Keystore / Config / MCP / ACP

**Network sub-screen:**

- listen_addr (read-only after start).
- seeds list (add/remove).
- max_peers (read-only after start).
- network_id (read-only).

**Peers sub-screen:**

- Peer list (same as Dashboard Peers panel).
- Ban/unban buttons.
- Add seed button.

**Keystore sub-screen:**

- **Two tabs (key isolation, ADR-0028 invariant #26):**
  - **Operator tab** — operator wallet (import/export, password change).
  - **Agent tab** — agent wallets (list, import, HD derive new, session
    key management).
- Wallet list (address, balance, type).
- Import/export (encrypted JSON, AES-256-GCM + PBKDF2).
- Password change.

**Config sub-screen:**

- Raw `config.toml` editor (CodeBlock, editable).
- Validation on save (parse + semantic checks).
- "Save & Restart" button (warns that node will restart).

**MCP sub-screen:**

- Enable/disable toggle (ADR-0029).
- Transport select (stdio / HTTP+SSE / both).
- HTTP listen addr (editable if HTTP+SSE enabled).
- Connected MCP clients list (live, via `NodeEvent` bus).

**ACP sub-screen:**

- Enable/disable toggle (ADR-0030).
- Active ACP sessions list (agent_id_a, agent_id_b, escrow_txid, status).
- Ban agent button.

---

## 7. Accessibility (invariant #27)

### 7.1. WCAG AA criteria enforced

| Criterion | How enforced |
|-----------|--------------|
| 1.4.1 Use of Color | Color is never the only indicator (e.g., peer score has text label) |
| 1.4.3 Contrast (Minimum) | Body text: ≥ 12:1 ratio (well above 4.5:1 minimum) |
| 2.1.1 Keyboard | All functionality operable via keyboard (Tab/Enter/Esc/arrows) |
| 2.1.2 No Keyboard Trap | Focus can always leave a component (Esc closes modals) |
| 2.4.3 Focus Order | Tab order follows visual order (left-to-right, top-to-bottom) |
| 2.4.7 Focus Visible | 2px `primary-500` outline on focused element |
| 2.5.5 Target Size | Min touch target 44×44 px (touchscreen support) |
| 3.3.1 Error Identification | Form errors identified in text (not just color) |
| 3.3.2 Labels or Instructions | All inputs have associated labels |
| 4.1.2 Name, Role, Value | ARIA-like metadata via `egui::Widget::id()` + accessibility layer |

### 7.2. Audit harness

`crates/strangecoin-ui/tests/a11y_audit.rs` (implemented, UI-P02 Amendment B):

- `WidgetProbe` from each component's `a11y_probe(&ThemeManager)` (14/14) and
  each screen's `a11y_probes(&ThemeManager)` (5/5), for light **and** dark.
- Pure-Rust WCAG AA rules from §7.1 evaluated deterministically (no wall
  clock, no RNG, no network): `color-contrast`, `button-name`,
  `focus-visible`, `target-size`, `use-of-color`. Score = passes/total.
- `AccessibilityCIGate` is fail-closed: zero results, any violation, or a
  score below 100% fails the build.
- axe-core 4.9.1 is vendored (`vendor/axe.min.js`) and available as an opt-in
  harness behind `a11y-axe` (`STRANGECOIN_AXE_AUDIT=1`, `node` + `jsdom`).
  It is advisory only and never gates CI.
- `S5-ui-P03` (ADR-0031 Amendment H): the exact pin `=0.30.0` already enables
  `accesskit` by default in eframe (`accesskit 0.17.1` + platform backends), so
  no breaking upgrade and no Tauri+Web migration in Stage 5. Native screen-reader
  end-to-end verification and full AccessKit label/role population from i18n are
  Stage 6+ criteria (`docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`); this pure-Rust
  gate remains authoritative.
- CI gate: `cargo test -p strangecoin-ui --features a11y-audit` must pass
  on every PR. Failures block merge.

### 7.3. Per-screen audit tests

`crates/strangecoin-ui/tests/screens_a11y.rs` (5 named tests in one file —
Cargo does not auto-discover integration tests in nested directories):

- `wallet_screen_a11y_probes_pass_gate` — Send/History/Contracts tabs.
- `dashboard_screen_a11y_probes_pass_gate` — Peers/Sync/Mempool/Blocks panels.
- `tx_detail_screen_a11y_probes_pass_gate` — Overview/Receipt/Witness/Events panels.
- `agent_activity_screen_a11y_probes_pass_gate` — Feed + Filter sidebar.
- `settings_screen_a11y_probes_pass_gate` — Network/Peers/Keystore/Config/MCP/ACP sub-screens.

### 7.4. Manual review items

Some WCAG AA criteria require manual review (cannot be fully automated):

- **Dynamic content live-regions** (e.g., toasts, peer score updates) —
  manual review ensures screen readers announce changes.
- **Heading hierarchy** — manual review ensures logical heading levels (h1
  → h2 → h3, no skips).
- **Link purpose** — manual review ensures link text is descriptive (not
  "click here").

These are documented in `docs/spec/ui_professional.md` (this file) per
screen, and reviewed in PR review.

#### 7.4.1 Per-screen manual review items (UI-P05)

- **Wallet** — toast announcements after Send/batch calls (`loading` /
  `success` / `error`) must be announced by a screen reader; ABI viewer code
  blocks must have a descriptive heading (h2/h3 order).
- **Dashboard** — live peer-score and mempool count changes must not rely on
  color alone (text labels enforced by the gate); block-detail modal heading
  hierarchy (h2 → h3) must be reviewed manually.
- **Transaction Detail** — lazy Verify result (`verified` / `verification
  failed`) is a dynamic status region; receipt/witness "unavailable" text must
  be announced, not inferred from a missing panel.
- **Agent Activity** — filter changes update the feed without a page load;
  the screen reader must announce the new match count. The ACP detail modal
  (opened from an unavailable/legacy-index row) must trap and restore focus,
  and unavailable markers must be read as text ("live source unavailable (no fabricated data)").
  BF-S5-008: the "0 stubs in production strings" grep gate covers en/ru/zh
  catalogs (`gen_i18n.py --check` enforces 0 `stub`/`заглушка`/`占位` literals).
   `sponsor_tx` rows are live (deterministic txid) since S5-core-P06 / ADR-0032.
   **S5-ui-P02 (ADR-0036 Amendment G)** adds the AA screen (session keys, social
   recovery wizard, paymaster quota): every control's scope, height-based TTL,
   guardian threshold and paymaster availability is exposed as text (not color),
   and `NodeEvent::UserOpLifecycle` state changes are announced in a status
   region; absent contracts or inactive SCIP-6 read as explicit unavailable text.
- **Settings** — Save-and-Restart confirmation and all fail-closed operator
  errors (ban/unban, seed, MCP/ACP toggles, config validation) must be
  announced as text. The Operator/Agent keystore tabs must expose their names
  as tabs (not just color), and unavailable registries must be read from the
  `note` text.

Automated coverage: `tests/screens/{wallet,dashboard,tx_detail,agent_activity,
settings,aa}_a11y.rs` plus the aggregate `tests/screens_a11y.rs` run the pure-Rust
WCAG AA gate for all six screens in light and dark themes. The vendored
axe-core harness remains opt-in and advisory (§7.2).

#### 7.4.2 Web focus / keyboard checklist (S4-ui-P04)

Automated in all three SPAs (`tests/a11y.test.tsx`, no new npm dependencies):

- Skip link (`.skip-link`) has a nonempty accessible name; `main#main` is
  programmatically focusable (`tabindex="-1"`) and is the skip target.
- Tab order follows DOM order: no positive `tabindex` on any control.
- Every `button` / link / input / select / textarea has an accessible name
  (`aria-label`, `title`, associated `<label>`, or text content).
- Focus visibility uses the shared token (`--sc-focus-ring` from `tokens.toml`)
  via `:focus-visible`; contrast of focus/foreground pairs is verified by
  `tests/token_contrast.rs` and `gen_tokens.py --check`.

Manual PR review (jsdom has no layout or real focus simulation — honest FBP):

- Modal/drawer traps focus while open and restores it to the invoking control
  on close; Escape closes and returns focus.
- Toast and status changes are announced once (live region), not repeatedly.
- Heading hierarchy (h1 → h2 → h3) is logical on each page; deep links move
  focus to the new page heading rather than leaving focus in the header.
- Touch targets respect `--sc-target-min` (44 px) on mobile widths; real
  reflow at 720 px / 480 px and safe-area insets are checked manually (jsdom has
  no layout; `tests/responsive.test.ts` verifies the CSS/HTML/manifest contract
  deterministically — ADR-0033).

---

## 8. Strangler migration

### 8.1. Order

Per `prompt-stage3.md` §10:

1. **UI-P02** — design system + components + tokens + themes + i18n + a11y
   audit harness. `crates/strangecoin-ui/` created as workspace member.
2. **UI-P03** — wallet screen migration (Send/History/Contracts).
   `src/gui/` becomes thin launcher. Old `src/gui/wallet_view.rs` removed.
3. **UI-P04** — node dashboard + transaction detail (receipts, witness
   proofs).
4. **UI-P05** — agent activity + settings + full a11y audit + strangler
   closeout + Changelog 4.0.0.

### 8.2. `src/gui/` post-migration

After UI-P05 closeout, `src/gui/` contains only:

```rust
// src/gui/mod.rs (final form, ~30 lines)

use eframe::egui;
use strangecoin_ui::App as UiApp;

pub struct GuiApp {
    ui_app: UiApp,
}

impl egui::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.ui_app.update(ctx, frame);
    }
}

pub fn run_gui(node: Arc<BlockchainFacade>) -> eframe::Result<()> {
    let ui_app = UiApp::new(node);
    eframe::run_native(
        "Strangecoin",
        eframe::NativeOptions::default(),
        Box::new(move |_cc| Box::new(GuiApp { ui_app })),
    )
}
```

All business logic — wallet rendering, dashboard, agent activity, settings
— lives in `crates/strangecoin-ui/`.

### 8.3. `tests/two_clients.rs` invariant

The headline integration test `tests/two_clients.rs` (verifies 100 signed
transfers across 5 wallets settle to `[0,0,0,0,10000]`) must remain green
throughout the migration. The test does not depend on specific UI code —
it drives `BlockchainFacade` directly. If the test breaks due to UI
changes, the test is fixed to use the new launcher (`GuiApp`), but test
coverage is not reduced.

---

## 9. Crate structure

```
crates/strangecoin-ui/
├── Cargo.toml           # strangecoin-ui = "0.1.0", features = ["eframe_egui", "a11y-audit"]
├── src/
│   ├── lib.rs           # UiBackend trait, EframeEguiBackend impl, App struct
│   ├── tokens.rs        # Token types/accessors (data generated from TOML)
│   ├── tokens_generated.rs # generated data (do not edit)
│   ├── theme.rs         # Theme enum, ThemeManager (semantic roles)
│   ├── i18n.rs          # Localization via fluent (catalogs generated)
│   ├── components/      # 14 components
│   │   ├── button.rs
│   │   ├── input.rs
│   │   ├── card.rs
│   │   ├── table.rs
│   │   ├── modal.rs
│   │   ├── drawer.rs
│   │   ├── toast.rs
│   │   ├── tabs.rs
│   │   ├── breadcrumb.rs
│   │   ├── badge.rs
│   │   ├── avatar.rs
│   │   ├── stat.rs
│   │   ├── chart.rs
│   │   └── codeblock.rs
│   └── screens/
│       ├── wallet/         # mod.rs, send.rs, history.rs, contracts.rs
│       ├── dashboard/      # mod.rs, peers.rs, sync.rs, mempool.rs, blocks.rs
│       ├── tx_detail/      # mod.rs, overview.rs, receipt.rs, witness.rs, events.rs
│       ├── agent_activity/ # mod.rs, feed.rs, filter.rs
│       └── settings/       # mod.rs, network.rs, peers.rs, keystore.rs, config.rs, mcp.rs, acp.rs
├── locales/
│   ├── en/main.ftl
│   ├── ru/main.ftl
│   └── zh/main.ftl
├── tests/
│   ├── a11y_audit.rs            # axe-core audit harness
│   ├── component_snapshot.rs    # snapshot tests (light/dark)
│   └── screens/
│       ├── wallet_a11y.rs
│       ├── dashboard_a11y.rs
│       ├── tx_detail_a11y.rs
│       ├── agent_activity_a11y.rs
│       └── settings_a11y.rs
└── examples/
    └── gallery.rs       # design system gallery (renders all components)
```

**Dependencies:**

Actual pins in `crates/strangecoin-ui/Cargo.toml` (ADR-0031 Amendment A/B,
Stage 4 Pin Policy): `eframe = "=0.30.0"`, `egui = "=0.30.0"`,
`fluent = "=0.16.1"`, `unic-langid = "=0.9.6"`, `toml = "=1.1.8"`, plus
`serde`, `serde_json`, `tracing`, `hex`, `regex`; dev `insta = "=1.49.0"`.
The crate is headless: no `strangecoin-core`/monolith dependency, data arrives
through backend seams. `fluent-bundle`, `secp256k1` and `blake3` are not direct
UI dependencies (the earlier list was stale).

---

## 10. Anti-goals

- **No new render backend in Stage 4.** Retain `eframe`/`egui`; Tauri+Web /
  iced / slint are alternatives considered and deferred (ADR-0031).
- **No mobile UI (iOS/Android).** ADR-0033 (`S5-ui-P03`) settles PWA-first:
  responsive web pass + Web App Manifest only; native wrapper, offline keystore
  and push remain Stage 6+ behind the readiness criteria in ADR-0033 §Decision.3.
- **No custom design system framework.** Hand-rolled; no external egui
  design system dependency (none exists).
- **No live Theming editor.** Theme is config-driven (`ui.theme`); a UI
  editor for theme tokens is Stage 5+ nice-to-have.
- **No A/B testing framework.** Out of scope for Stage 4.

---

## 11. References

- [ADR-0031](../ADR/0031-professional-ui-replacement.md)
- [ADR-0009](../ADR/0009-events-bus.md) — NodeEvent bus (reused for dashboard live updates)
- [ADR-0024](../ADR/0024-storage-schema-and-engine.md) — Storage (indices for tx detail screen)
- [ADR-0028](../ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md) — Agent vision (Agent Activity screen, key isolation in Settings/Keystore)
- [ADR-0029](../ADR/0029-mcp-server.md) — MCP server (Settings/MCP sub-screen toggles)
- [ADR-0030](../ADR/0030-acp-agent-communication-protocol.md) — ACP (Settings/ACP sub-screen toggles, Agent Activity content)
- [agent_integration.md](agent_integration.md)
- [acp_messages.md](acp_messages.md)
- [mcp_server.md](mcp_server.md)
- [ARCHITECT.md §19.3/§19.5/§19.6](../../analytics/ARCHITECT.md)
- [prompt-stage3.md §10 UI-P01..UI-P05](../../analytics/prompt-stage3.md)
- [WCAG 2.1 AA](https://www.w3.org/TR/WCAG21/)
- [axe-core](https://github.com/dequelabs/axe-core)
- [fluent](https://projectfluent.org/)
- [egui](https://github.com/emilk/egui)
