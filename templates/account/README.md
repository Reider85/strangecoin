# {{name}} — Strangecoin account contract (AA template)

Scaffolded by `cargo strangecoin new {{name}} --account` (S5-core-P05, ADR-0041).

The JSON ABI in `src/lib.rs` declares `validateUserOp` (delegated EntryPoint
validation, precompile `0x08`) and `execute`. `contract.wat` is the verified
local artifact: `cargo strangecoin test` deploys it in an in-process regtest
devnet and checks deterministic output.

Add session-key scope (target + method, height TTL) or guardian-threshold
recovery logic to the WAT body before production use. Real paymaster
sponsorship lands with ADR-0032 / `S5-core-P06`.
