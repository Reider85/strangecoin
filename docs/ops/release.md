# Release dry-run (BF-S3-P05 follow-up, S4-res-P04)

`release.yml` gained a `workflow_dispatch` input `dry_run` (default `false`).
A dry run builds every asset and exercises the `sign` job — including its one
bounded cosign retry (5 s pause, then a second attempt) — but **skips**
`provenance` asset upload and the `release`/GitHub Release publish job. This
lets an operator confirm that the sign step works without publishing anything.

## Recipe

1. `Actions → Release → Run workflow`.
2. Set `ref` to the commit to rehearse (default `master`).
3. Set `tag_name` to a **new, non-stage** rehearsal tag, e.g.
   `v4.0.0-stage4-dryrun-1` (stage tags are immutable — `preflight` will refuse
   to move `v4.0.0-stage4`; `allow_retag: true` is for that explicit case only,
   never for a dry run).
4. Set `prerelease: true` and `dry_run: true`.
5. Confirm in the workflow run that:
   - `preflight` passes;
   - all 6 build matrix cells produce an asset (macOS cells may be
     `continue-on-error`);
   - `aggregate-hashes` collects `hash.txt` from every cell;
   - `sign` creates `*.cosign` + `*.cosign.pem` for every asset (look for the
     `cosign sign-blob failed — retrying once after 5s` warning if the first
     attempt failed);
   - `release` and `provenance upload-assets` are skipped.

The full v4 asset set (6 binaries + `SHA256SUMS.txt` + cosign signatures +
SLSA provenance) is checked in **S4-VER-P02**, not here.

## Sign-job failure: root cause and fix

Run #15 (https://github.com/Reider85/strangecoin/actions/runs/48281579981,
`v4.0.0-stage4`) failed in `Sign artifacts` with
`Error: must specify --bundle with --new-bundle-format` on all six
`cosign sign-blob` calls; `Create Release` was skipped, so the GitHub Release
contains only the SLSA asset. Same symptom in run #14
(44571036571, `v3.0.0-stage3`), where the exact cause was previously recorded
as not verified.

Cause (established from the authenticated job log and upstream cosign source):
dependabot commit `ed53558` (2026-11-10) bumped
`sigstore/cosign-installer` `v3.7.0` -> `v4.1.3`. The old action installed
cosign **v2.4.1** by default, the new one installs **v3.1.4**, where
`--new-bundle-format` defaults to `true` and `sign-blob` rejects an invocation
without `--bundle`. This job emits legacy `--output-signature` /
`--output-certificate` files, so the failure was deterministic — the bounded
OIDC retry could not help.

Fix: `release.yml` pins `cosign-release: 'v2.4.1'` (the exact version of the
last green release run 40897214764, `v2.0.0-stage2`). The
`.cosign`/`.cosign.pem` asset contract and all `cosign verify-blob` procedures
stay unchanged. `.github/dependabot.yml` ignores major bumps of
`sigstore/cosign-installer` so a blind action bump cannot switch the cosign
major again. The retry and diagnostics are kept for genuine transient OIDC.

## Honesty note (FBP10)

The dry run, cosign OIDC signing and SLSA verification are CI-only. The
development host has no Docker daemon, no `cosign` binary and no signing
identity, so their live behaviour is **not verified locally**; `actionlint`
checks the workflow definition only.

Fix verified by dry run #16:
https://github.com/Reider85/strangecoin/actions/runs/48315202454 — head
`3676390`, `dry_run: true`, conclusion **success**: all 6 build cells green,
`aggregate-hashes` green, `Sign artifacts` green, `SLSA Provenance` /
`Create Release` / `Notify on Release failure` skipped as designed. The sign
job log confirms `GitVersion: v2.4.1`, six `.cosign` + six `.cosign.pem` files
written, and no `--new-bundle-format` error or retry warning. The tag
`v4.0.0-stage4` is **not** republished by a dry run — its GitHub Release still
holds only the SLSA asset; publishing is a separate operator action.
