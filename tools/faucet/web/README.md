# Strangecoin faucet web UI (S4-ui-P03)

Static SolidJS + Vite SPA for the S4-core-P06 faucet service. Published by
`.github/workflows/pages.yml` under `/faucet/`; source in `tools/faucet/web/`.
Contract: `docs/spec/faucet_web.md`, stack decision: ADR-0036 Amendment B.

## Run locally

Portable Node 22.23.5 / npm 10.9.9 (CI pins the same version):

```
$env:PATH = "<node-v22.23.5-win-x64>;$env:PATH"
cd tools\faucet\web
npm ci
npm run dev            # vite dev server, proxies /fund and /status to :8548
npm test               # vitest
npm run axe            # axe-core 4.9.1, 0 critical
npm run build          # tsc --noEmit && vite build -> dist/
```

`faucet-config.json` (in `public/`) is fetched at startup; no backend origin is
hardcoded. For a local faucet on `127.0.0.1:8548` set `faucetBaseUrl` to that
origin and add the dev origin to `allowed_origins` in `faucet.toml` (the backend
reflects **only the first** origin into CORS).

## End-to-end walkthrough

1. `sc devnet start --data-dir <dir> --rpc-port 8545 --ws-port 8546`
2. `STRANGECOIN_FAUCET_PASSWORD=… cargo run --bin faucet -- init-wallet …`
   with the `DEVNET ONLY` mnemonic (see `tools/faucet/README.md`).
3. `STRANGECOIN_FAUCET_PASSWORD=… cargo run --bin faucet -- serve --config …`
4. Open the SPA, paste a `rsc1…` address, submit, then follow the txid link to
   `/explorer/#/tx/{txid}`. The transaction is **pending** until a real block
   includes it (`sc devnetMine` crafts empty blocks).

## Honesty

- Devnet has `captcha_required=false`; the widget is hidden. With captcha on but
  no configured site key the page says so and disables submit — never a fake token.
- All backend error codes are mapped to human text in `src/api/messages.ts`;
  raw JSON and backend message strings are never rendered.
- `npm` checks are CI-authoritative (`ci.yml` job `faucet-web`) when Node is not
  on the developer host PATH.
