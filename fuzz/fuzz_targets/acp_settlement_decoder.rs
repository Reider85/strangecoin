//! AI-P08: arbitrary bytes must decode into typed values or typed errors,
//! never a panic. Covers deposit / release / refund / automatic-timeout.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_core::escrow::{
    decode_deposit, decode_refund, decode_refund_timeout, decode_release,
};

fuzz_target!(|data: &[u8]| {
    let _ = decode_deposit(data);
    let _ = decode_release(data);
    let _ = decode_refund(data);
    let _ = decode_refund_timeout(data);
    // Fixed-point property: a strict decoder never accepts trailing bytes.
    if let Ok(id) = decode_refund_timeout(data) {
        let mut extended = data.to_vec();
        extended.push(0);
        assert!(decode_refund_timeout(&extended).is_err());
        assert_eq!(id, decode_refund_timeout(data).expect("stable"));
    }
});
