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

## Honesty note (FBP10)

The dry run, cosign OIDC signing and SLSA verification are CI-only. The
development host has no `gh` CLI, no Docker daemon and no signing identity, so
their live behaviour is **not verified locally**. Run #14 (2026-11-19) failed
in `sign` with exit 1 and no public log; the bounded retry and diagnostic
`find artifacts` step were added for exactly that case, but the fix is proven
only by workflow definition review until a hosted dispatch succeeds.
