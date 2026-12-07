//! S4-res-P02: canonical state-witness v1 decoder (ADR-0024 Amendment D).
//!
//! Contract: arbitrary bytes either produce a typed `&'static str` decode
//! error or a witness whose canonical re-serialization is byte-identical to
//! the input (the decoder enforces sorted addresses + no trailing bytes).
//! A panic or a round-trip mismatch is a crash.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(witness) = strangecoin_core::state::witness::deserialize_state_witness(data) {
        let encoded = strangecoin_core::state::witness::serialize_state_witness(&witness);
        assert_eq!(encoded, data, "witness v1 decode/encode must be canonical");
    }
});
