//! S4-res-P02/S4-res-P03: canonical state-witness decoder (v1 — ADR-0024
//! Amendment D, v2 — Amendment E).
//!
//! Contract: arbitrary bytes either produce a typed `&'static str` decode
//! error or a witness whose canonical re-serialization is byte-identical to
//! the input (the decoder enforces sorted addresses/slots + no trailing
//! bytes). The first byte selects the codec: `1` keeps the v1 round-trip,
//! `2` exercises the storage-proof/code-preimage v2 decoder; any other byte
//! must fail closed. A panic or a round-trip mismatch is a crash.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::state::witness::{
    deserialize_state_witness, deserialize_state_witness_v2, serialize_state_witness,
    serialize_state_witness_v2,
};

fuzz_target!(|data: &[u8]| {
    match data.first() {
        Some(1) => {
            if let Ok(witness) = deserialize_state_witness(data) {
                assert_eq!(
                    serialize_state_witness(&witness),
                    data,
                    "witness v1 decode/encode must be canonical"
                );
            }
        }
        Some(2) => {
            if let Ok(witness) = deserialize_state_witness_v2(data) {
                assert_eq!(
                    serialize_state_witness_v2(&witness),
                    data,
                    "witness v2 decode/encode must be canonical"
                );
            }
        }
        _ => {
            let _ = deserialize_state_witness_v2(data);
        }
    }
});
