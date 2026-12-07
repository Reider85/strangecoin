# Strangecoin Web Explorer (S4-ui-P01)

Professional read-only SPA over the S4-core-P05 explorer REST API. Stack:
SolidJS + Vite + TypeScript, pinned in `package.json`/`package-lock.json`
(ADR-0036). See `docs/spec/ui_web.md` for the full contract.

## Requirements

Node `22.23.5` (CI pins this exact version; `engines: >=22.12 <23`), npm `10.9.9`.
Python 3.11 for the deterministic token/CSS check.

## Development

```bash
python ../../../web-kit/gen_tokens.py --check   # regenerate with --write
cd tools/explorer/web
npm ci
npm run dev        # http://127.0.0.1:5173, /api proxied to 127.0.0.1:8547
```

For a live backend, start a node with `--features explorer` and:

```toml
[explorer]
enabled = true
http_port = 8547
allowed_origins = ["http://127.0.0.1:5173"]
```

`sc devnet start` exposes only JSON-RPC on `:8545`/`:8546`; it does not start
the explorer listener. Use the six-page HTTP smoke below for deterministic
verification, or put both listeners behind one reverse proxy for live work.

## Verification

```bash
npm run build      # tsc --noEmit && vite build
npm test           # 21 tests: client, i18n parity, golden search, 6-page smoke, snapshots
npm run axe        # axe-core 4.9.1, six pages, 0 critical violations
npm audit --audit-level=high
```

## Configuration (no hardcoded origin)

`public/explorer-config.json` is copied into `dist/`:

```json
{ "apiBaseUrl": "", "rpcUrl": null }
```

- `apiBaseUrl: ""` → same-origin `/api/v1`; set an origin/prefix for a reverse proxy.
- `rpcUrl` → JSON-RPC for `sc_getTip`/`sc_getWitness`; `null` keeps the witness
  UI honestly marked `unavailable`. The RPC listener has no CORS — proxy it.
- Build-time fallbacks: `VITE_EXPLORER_API_URL`, `VITE_RPC_URL`.

## Static hosting

`npm run build` writes `dist/`. Hash routes (`#/tx/…`, `#/block/…`,
`#/address/…`, `#/contract/…`, `#/search?q=…`) need no server rewrites. CI
uploads the artifact as `strangecoin-explorer-web`; S4-ui-P03 publishes it
under `/explorer/` in the single GitHub Pages deployment (docs at `/`).

## Honesty notes

`difficulty`, `emission`, `peers`, non-tip receipts, historical events, ABI and
source verification are displayed as `unavailable`, not fabricated. See
`docs/spec/ui_web.md` §6.
