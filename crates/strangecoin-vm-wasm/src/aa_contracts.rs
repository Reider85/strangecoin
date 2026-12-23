//! Reference AA account WAT builders (S5-core-P05 / ADR-0041 §6).
//!
//! Shared by the example contracts and the wallet-side AA UX adapter
//! (S5-ui-P02 / ADR-0036 Amendment G): `strangecoin-ui` stays headless while
//! the node adapter deploys these exact modules on devnet/regtest.

use strangecoin_core::aa::validate_user_op_selector;

/// Session-key validator. Returns 1 only while `height <= deadline` and the
/// call is a `validateUserOp` invocation.
pub fn session_key_validator_wat(deadline_height: u64) -> String {
    format!(
        r#"(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (import "sc" "block_context" (func $block_context (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "main") (result i32)
    (drop (call $input_read (i32.const 0) (i32.const 256)))
    (drop (call $block_context (i32.const 512) (i32.const 128)))
    (if (i32.ne (i32.load (i32.const 0)) (i32.const {selector}))
        (then (return (i32.const 0))))
    (if (i64.gt_u (i64.load (i32.const 512)) (i64.const {deadline}))
        (then (return (i32.const 0))))
    (i32.const 1)))"#,
        selector = i32::from_le_bytes(validate_user_op_selector()),
        deadline = deadline_height,
    )
}

/// Social-recovery multisig: the WAT enforces the guardian threshold over a
/// pre-verified approval count placed in `input[4]`.
pub fn social_recovery_wat(threshold: u32) -> String {
    format!(
        r#"(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "main") (result i32)
    (drop (call $input_read (i32.const 0) (i32.const 64)))
    (if (i32.lt_u (i32.load8_u (i32.const 4)) (i32.const {threshold}))
        (then (return (i32.const 0))))
    (i32.const 1)))"#,
        threshold = threshold,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_embed_height_deadline_and_threshold() {
        assert!(session_key_validator_wat(77).contains("i64.const 77"));
        assert!(social_recovery_wat(3).contains("i32.const 3"));
    }
}
