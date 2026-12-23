# ADR-0033: Mobile UI strategy — PWA-first, native wrapper deferred

## Status

Accepted (2026-12-24) — `S5-ui-P03` (`analytics/prompt-stage5.md` §S5-ui-P03).
This ADR is committed **before** the code commit per the Stage 5 amendment-first
gate (§3 #2, BF-S4-P09). It resolves the reserved BACKLOG §5 slot
«Mobile UI (iOS/Android) | 5+ | ADR-0033» and complements ADR-0031 Amendment H
(egui accessibility maturity decision). No consensus change, no new Rust or npm
runtime dependency.

**Honest scope:** Stage 5 delivers a *decision plus a bounded responsive/PWA
spike* on the existing web SPAs — **not** a mobile application, not a native
wrapper, not offline transaction signing. Full mobile implementation remains
Stage 6+ (anti-goal table in `analytics/prompt-stage5.md` §5).

## Context

Stage 4 ships one desktop GUI (`eframe`/`egui =0.30.0`, ADR-0031) and three
browser SPAs on the exact-pinned SolidJS + Vite + TypeScript stack (ADR-0036):
`tools/explorer/web/` (10 pages), `tools/agent-console/` (5 pages),
`tools/faucet/web/` (1 page). All three share:

- `assets/design/tokens.toml` v2 → `tools/web-kit/tokens.css` + generated egui
  tokens (`crates/strangecoin-ui/src/tokens_generated.rs`, ADR-0031 Amendment G);
- one i18n catalog (`assets/design/i18n/*.ftl` + `key_map.toml`, 100 % en/ru/zh
  key parity in all four products);
- deterministic WCAG AA gates (pure-Rust `accessibility.rs` for egui, `axe-core
  =4.9.1` with 0 critical violations for web, unified `tests/token_contrast.rs`);
- hash routing and `base: './'`, published as one GitHub Pages artifact at
  `/explorer/`, `/console/`, `/faucet/` (ADR-0036 Amendment D).

`docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` records the mobile gap: the SPAs are
usable in a mobile browser viewport, but there is no mobile-specific layout
verification, no installability metadata, and no push/offline keystore. The dev
host has Node 22.23.5 (portable) and no Android/iOS toolchain, WebView SDK or
Apple developer identity; local mobile native builds are not verifiable.

## Criteria

Any candidate mobile strategy is judged against:

| Criterion | Requirement |
|-----------|-------------|
| **A11y maturity** | Real platform/browser accessibility tree (WCAG AA invariant #27), screen-reader testability on CI, no regression of existing gates |
| **i18n** | Reuse of the single en/ru/zh catalog; no second translation pipeline |
| **Design reuse** | Reuse `assets/design/tokens.toml` + `tools/web-kit/` primitives; no duplicated palette or component set |
| **Supply chain** | Exact pins, reproducible builds (SLSA L3 provenance, `release.yml`), bounded `npm audit` surface |
| **Rust stack** | Avoid a second UI framework and a heavyweight webview/bridge unless mobile requirements justify it |
| **Cost / verifiability** | Buildable and testable in existing CI jobs on this host; honest FBP for anything CI-only |
| **Honesty** | No «mobile app is coming» promise; explicit boundary between web-installable and native capabilities |

## Candidate matrix

| Candidate | A11y maturity | i18n / token reuse | Supply chain | Rust stack / cost | Verdict |
|-----------|---------------|--------------------|--------------|-------------------|---------|
| **PWA-first** (responsive pass + Web App Manifest on the three SPAs) | Browser accessibility tree + existing axe/contrast gates; no native AT yet | 100 % reuse (single catalog + tokens) | Zero new deps; Pages artifact unchanged | No new framework; smallest cost, fully verifiable locally | **Chosen for Stage 5** |
| **Tauri Mobile** (webview wrapper over the SPAs) | Webview AT + future native plugins; platform WebView version drift | Full reuse of SPA assets | New Rust/webview + mobile toolchain deps; SLSA/reproducible-build rework | Heavyweight bridge; iOS/Android SDK required; not locally verifiable | Deferred to Stage 6+ with readiness gates below |
| **React Native** | Native AT via RN accessibility props, requires a11y re-audit of every screen | New i18n + style pipeline (tokens translation layer) | Large JS dependency tree, separate lockfile | Non-Rust UI stack, duplicate component library | Rejected |
| **Native Kotlin + Swift** | Best platform AT | No reuse of SPA components; tokens would need porting | Two separate toolchains and release pipelines | Two codebases, highest cost | Rejected |

## Decision

**Adopt PWA-first as the Stage 5 mobile strategy.**

1. **Bounded spike (Stage 5):** a responsive web pass across all three SPAs —
   mobile breakpoints (`max-width: 720px`, `max-width: 480px`), safe-area viewport
   handling, 44 px touch targets from `--sc-target-min`, horizontal scrolling for
   wide tables — plus a valid Web App Manifest per SPA generated from
   `assets/design/tokens.toml` (`tools/web-kit/gen_pwa.py --check`), and an
   automated `tests/responsive.test.ts` in each SPA. This is useful regardless of
   any future native decision and adds zero runtime dependencies.
2. **No native wrapper in Stage 5.** No Tauri Mobile / Capacitor skeleton, no
   Android/iOS project, no push notifications, no offline keystore. Installability
   is browser-mediated (manifest + icon); no service worker / offline cache is
   shipped in Stage 5. The honest user promise is «responsive, installable web
   surfaces», not «mobile application».
3. **Stage 6+ native readiness criteria** (all must hold before a wrapper ADR):
   - a concrete user requirement that browser PWA cannot satisfy (background
     push, OS secure keystore / biometric gating, deep-link OS integration);
   - reproducible mobile CI build (Android SDK + Xcode runners) and SLSA
     provenance compatible with `release.yml`;
   - native accessibility verification with real screen readers (VoiceOver,
     TalkBack) — not only jsdom/axe;
   - an explicit key-isolation design: mobile signing keys must never be stored
     in `localStorage` or in the same origin as the web session token
     (ADR-0031 Amendment F precedent);
   - packaging/signing identity and distribution channel defined.

## Consequences

### Positive

- Zero new supply-chain dependencies; all existing design-system, i18n, contrast
  and axe gates stay green and single-source.
- One responsive pass improves every phone/tablet browser visit to explorer,
  agent console and faucet, including low-end devices that cannot install a
  webview-based app.
- Decision is falsifiable: readiness criteria in §Decision.3 prevent an
  unplanned native rewrite and keep the mobile scope honest.

### Negative / honest limitations

- No offline transaction signing, no background push, no OS biometric keystore;
  browser-installability without a service worker is partial (manifest-driven
  install prompt where supported, no offline HTML cache).
- jsdom cannot verify real mobile layout, scroll/reflow or touch gesture
  behaviour; `tests/responsive.test.ts` asserts deterministic CSS/HTML/manifest
  contracts, with manual PR review as documented FBP.
- Native mobile builds and real screen-reader testing remain unverified on the
  Windows dev host (CI-only / Stage 6+ residual).

## References

- [ADR-0031 Amendment H](0031-professional-ui-replacement.md) — egui a11y
  maturity decision (retain `=0.30.0`, incremental AccessKit adoption).
- [ADR-0036](0036-web-ui-stack.md) — web SPA stack, npm pin policy and one Pages
  deploy (Amendments A–G).
- [docs/spec/ui_professional.md](../spec/ui_professional.md) — WCAG AA gate
  (invariant #27) and manual review checklist.
- [analytics/BACKLOG.md](../../analytics/BACKLOG.md) §5 — Mobile UI residual.
- [analytics/prompt-stage5.md](../../analytics/prompt-stage5.md) §S5-ui-P03 —
  prompt, КГ and anti-goal «Полная mobile-реализация | 5+».
