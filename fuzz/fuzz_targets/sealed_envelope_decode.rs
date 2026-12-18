//! S5-core-P04 (ADR-0040): sealed envelope decoder must be total and canonical.
//!
//! Arbitrary bytes either fail closed with a typed `EnvelopeError` or decode to
//! an envelope whose canonical re-serialization is byte-identical to the
//! input. Panics and non-canonical round-trips are crashes.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::mempool::encrypted::{
    deserialize_sealed_envelope, serialize_sealed_envelope,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(envelope) = deserialize_sealed_envelope(data) {
        assert_eq!(
            serialize_sealed_envelope(&envelope),
            data,
            "sealed envelope decode/encode must be canonical"
        );
    }
});
