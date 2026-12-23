# Faucet web UI contract (S4-ui-P03)

**Status:** Implemented 2026-12-07 (`[S4-ui-P03]`), spec v1.0.
**Backend:** `docs/spec/faucet.md` (S4-core-P06). **Stack:** ADR-0036 + Amendment B.
**Artifact:** `tools/faucet/web/`, published at `/faucet/` by `.github/workflows/pages.yml`.

## 1. Scope

Public form for testnet/devnet test coins. No secrets, no signing keys, no
backend changes. The node never starts the faucet; the operator runs the
separate `faucet serve` process on loopback (`127.0.0.1:8548` by default).

The UI is a single hash-routed page (SolidJS + Vite + TS, exact pins inherited
from ADR-0036). No raw JSON is ever shown to the user.

## 2. Runtime configuration

`public/faucet-config.json` is fetched at startup via the shared
`tools/web-kit/ts/config.ts` loader; build-time `VITE_*` values are defaults.

| Key | Default | Meaning |
|-----|---------|---------|
| `faucetBaseUrl` | `import.meta.env.VITE_FAUCET_API_URL ?? ''` | same-origin by default; set to `http://127.0.0.1:8548` for local dev |
| `explorerUrl` | `import.meta.env.VITE_EXPLORER_URL ?? '/explorer/'` | base for the txid deep link |
| `captchaProvider` | `null` | `turnstile` or `null` |
| `captchaSiteKey` | `null` | external widget site key |

No backend host is hardcoded. The backend reflects only `allowed_origins.first()`
into CORS (`src/faucet/api.rs:142-146`); the operator must list the Pages origin
(and the local dev origin) in `faucet.toml`. Mismatches produce a typed
network-error message, never a fabricated success.

## 3. API mapping

`GET /status` → `FaucetStatus` (all fields from `src/faucet/api.rs:76-97`):
`service`, `version`, `chain_id`, `node_chain_id`, `network`, `address`,
`balance`, `min_balance`, `funds_available`, `amount_per_request`,
`requests_per_ip_per_day`, `requests_per_address_per_day`, `captcha_required`,
`utc_day`, `clock_scope = "ops-service-only"`.

`POST /fund` request `{ address, captcha_token? }` → `{ txid, address, amount,
chain_id }`. Errors use the stable codes of `src/faucet/error.rs:46-60`:

| code | UI message (en) | Human meaning |
|------|-----------------|---------------|
| `rate_limited` | `Rate limit reached ({scope}); retry in {hours}h` | uses `retry_after_sec` + `Retry-After`; daily IP/address quota |
| `captcha_failed` | `Captcha verification failed; please try again` | never bypassed client-side |
| `chain_mismatch` | `Network mismatch: faucet serves only testnet/devnet` | chain-id fail-closed |
| `invalid_address` | `Invalid recipient address (expected rsc1/tsc1…)` | bech32 chain prefix check |
| `wallet_low` | `Faucet balance is low; contact the operator` | balance-floor alert |
| `upstream_unavailable` | `Faucet backend is unavailable; try later` | node RPC down |
| `bad_config` | `Faucet is misconfigured; contact the operator` | operator action |
| `internal_error`, `agent_funding_failed` | `Faucet request failed; contact the operator` | no leak of internals |

Unknown codes fall back to the generic message with the code shown once as a
small `data-error-code` attribute (accessible, not a raw JSON dump).

## 4. Captcha seam

- `captcha_required=false` (devnet default): widget hidden, `captcha_token` omitted.
- `captcha_required=true` + `captchaSiteKey=null`: honest `captcha unavailable`
  notice, submit disabled; no token is fabricated and no script is loaded.
- `captcha_required=true` + site key: Turnstile widget loaded from the provider
  origin; token injected into `captcha_token`. Rendering is isolated behind a
  `CaptchaWidget` seam so tests inject a deterministic fake token.

The widget never calls siteverify itself — that stays server-side and
loopback-only in the faucet backend (`docs/spec/faucet.md` FBP 1).

## 5. Result and honesty

On success: amount, chain_id, txid (monospace), link
`${explorerUrl}#/tx/${txid}`, and an explicit `pending` badge while the explorer
reports `height: null`. No confirmation is claimed before a block contains the
tx; `sc devnetMine` crafts empty blocks, so a fresh faucet tx remains pending
until a real block includes it. `GET /status.funds_available=false` disables
submit with an honest balance notice.

## 6. Determinism / a11y / i18n

- No `Date.now()`, `Math.random()` or wall-clock rendering; all values come from
  `/status` and `/fund`; injected `fetch` in tests.
- en/ru/zh 100% key parity (`tools/i18n.test.ts`); locale stored under
  `sc.faucet.locale` via the shared web-kit i18n helper. Catalogs are generated
  from `assets/design/i18n/{en,ru,zh}/faucet.ftl` + `key_map.toml` by
  `tools/web-kit/gen_i18n.py --check` (S4-ui-P04).
- axe-core 4.9.1: 0 critical violations on the page; `color-contrast` disabled in
  jsdom (no layout), contrast gated by `tools/web-kit/gen_tokens.py --check`
  plus the unified Rust `tests/token_contrast.rs` (egui + web). Skip link,
  labelled controls, focus ring and 44×44 targets inherited from
  `tools/web-kit/ts/ui.tsx` + `tokens.css`; `tests/a11y.test.tsx` also asserts
  focus/DOM invariants (S4-ui-P04).

## 7. Tests / evidence

`tools/faucet/web/tests/`: `client.test.ts` (status + all error-code mappings,
no raw JSON), `captcha.test.ts` (disabled / enabled-without-key / with-key),
`i18n.test.ts` (key parity), `golden.test.ts` + snapshot, `smoke.test.tsx`
(recorded `/status` + `/fund`), `a11y.test.tsx`.

E2E: `tests/faucet_explorer_e2e.rs` (`#[cfg(all(feature = "faucet", feature =
"explorer"))]`) shares one `BlockchainFacade` between `JsonRpcServer`,
`ExplorerServer` and the faucet router; `POST /fund` → `GET
/api/v1/txs/{txid}` = 200 with `height: null` (mempool, honest pending).

## 8. FBP (deviations recorded explicitly)

1. jsdom + recorded responses instead of a live browser/Playwright run.
2. In-process e2e stack instead of a black-box `sc devnet start --explorer`
   process; no backend/CLI change; pending tx is not confirmed by `sc devnetMine`.
3. Captcha provider is a seam; no live provider verified locally or in CI;
   devnet runs with captcha disabled.
4. CORS is limited by the backend's single `allowed_origins.first()` entry.
5. npm checks are CI-authoritative (`faucet-web` job, Node 22.23.5); the
   developer host has no Node on PATH, so local npm results are not claimed.
6. `S5-ui-P03` (ADR-0033 PWA-first): `tests/responsive.test.ts` asserts the
   mobile-breakpoint/viewport/manifest contract in jsdom, not real layout or
   touch gestures (manual PR review); no service worker, SVG-only icon, no
   native wrapper in Stage 5.
