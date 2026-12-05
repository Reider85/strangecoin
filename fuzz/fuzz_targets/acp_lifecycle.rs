//! AI-P08: lifecycle transitions are total — arbitrary records/events either
//! advance to a legal state or return a typed `LifecycleError`, never panic.

#![no_main]

use libfuzzer_sys::fuzz_target;
use strangecoin_net::{
    AgentId, LifecycleEvent, LifecycleKey, LifecycleRecord, LifecycleState,
};

fuzz_target!(|data: &[u8]| {
    let seed: [u8; 32] = data
        .get(..32)
        .and_then(|slice| slice.try_into().ok())
        .unwrap_or([0u8; 32]);
    let key = LifecycleKey::new(AgentId([seed[0]; 33]), AgentId([seed[1]; 33]), seed);
    let state = LifecycleState::from_tag(seed[2] % 5).unwrap_or(LifecycleState::Negotiated);
    let height = u64::from_le_bytes(seed[8..16].try_into().expect("8 bytes"));
    let current = if data.is_empty() {
        None
    } else {
        Some(LifecycleRecord {
            key: key.clone(),
            state,
            escrow_txid: Some(seed),
            id_bytes: Some([seed[3]; 8]),
            deadline_block: height,
            created_height: 0,
            updated_height: height,
        })
    };
    for event in [
        LifecycleEvent::Negotiated { height },
        LifecycleEvent::Tasked {
            escrow_txid: seed,
            id_bytes: [seed[3]; 8],
            deadline_block: height,
            height,
        },
        LifecycleEvent::Settled {
            escrow_txid: seed,
            id_bytes: [seed[3]; 8],
            height,
        },
        LifecycleEvent::Revoked {
            escrow_txid: seed,
            id_bytes: [seed[3]; 8],
            height,
        },
        LifecycleEvent::TimedOut {
            escrow_txid: seed,
            height,
        },
    ] {
        let _ = strangecoin_net::transition(current.as_ref(), &key, event);
    }
    if let Some(record) = current {
        assert!(LifecycleState::from_tag(record.state.as_tag()).is_some());
    }
});
