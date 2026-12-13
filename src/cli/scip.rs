//! S5-core-P01: `sc scip list|status <id> --data-dir <path>` (ADR-0037).
//!
//! Read-only operator view of the persisted SCIP activation registry. No
//! network, no clock, no RNG: output is a pure function of the `meta` CF
//! record, serialized through a BTreeMap so repeated calls match byte-for-byte.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::storage::{scip_registry, RocksDbEngine};
use strangecoin_core::consensus::{u256_div, u256_from_u64, u256_mul_sat};
use strangecoin_core::governance::SCIP_MAX_ID;

pub fn run(args: &[String]) -> Result<(), String> {
    let action = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| "usage: sc scip list|status <id> [--data-dir <path>]".to_string())?;
    let mut data_dir = PathBuf::from("./data/rocksdb");
    let mut id_arg: Option<&str> = None;
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(
                    iter.next()
                        .ok_or_else(|| "--data-dir needs a value".to_string())?,
                );
            }
            value if !value.starts_with("--") && id_arg.is_none() => id_arg = Some(value),
            other => return Err(format!("unknown scip argument `{other}`")),
        }
    }

    let engine = RocksDbEngine::open(&data_dir).map_err(|e| e.to_string())?;
    let registry = scip_registry::load(&engine).map_err(|e| e.to_string())?;
    match action {
        "list" => {
            if id_arg.is_some() {
                return Err("`sc scip list` takes no id".into());
            }
            for record in &registry.activations {
                println!(
                    "SCIP-{} version={} activation_height={}",
                    record.scip_id, record.consensus_version, record.activation_height
                );
            }
            if registry.activations.is_empty() {
                println!("no finalized SCIP activations");
            }
            Ok(())
        }
        "status" => {
            let raw = id_arg.ok_or_else(|| "sc scip status needs an id".to_string())?;
            let id: u32 = raw
                .parse()
                .map_err(|_| format!("invalid SCIP id `{raw}`"))?;
            if id == 0 || id > SCIP_MAX_ID {
                return Err(format!("SCIP id must be in 1..={SCIP_MAX_ID}"));
            }
            let record = registry.record_for(id);
            let last_window = registry.closed_windows.iter().next_back();
            let mut out = BTreeMap::new();
            out.insert("activated".to_string(), serde_json::json!(record.is_some()));
            out.insert(
                "activationHeight".to_string(),
                record
                    .map(|r| serde_json::json!(r.activation_height))
                    .unwrap_or(serde_json::Value::Null),
            );
            out.insert(
                "consensusVersion".to_string(),
                record
                    .map(|r| serde_json::json!(r.consensus_version))
                    .unwrap_or(serde_json::Value::Null),
            );
            out.insert("scipId".to_string(), serde_json::json!(id));
            out.insert(
                "closedWindows".to_string(),
                serde_json::json!(registry.closed_windows.len()),
            );
            if let Some((index, tallies)) = last_window {
                let tally = tallies.get(&id);
                out.insert("lastClosedWindow".to_string(), serde_json::json!(index));
                out.insert(
                    "supportBps".to_string(),
                    serde_json::json!(tally.map(support_bps).unwrap_or(0)),
                );
            } else {
                out.insert("lastClosedWindow".to_string(), serde_json::Value::Null);
                out.insert("supportBps".to_string(), serde_json::json!(0));
            }
            out.insert("thresholdBps".to_string(), serde_json::json!(7500));
            println!(
                "{}",
                serde_json::Value::Object(out.into_iter().collect::<serde_json::Map<_, _>>())
            );
            Ok(())
        }
        other => Err(format!("unknown scip action `{other}` (list|status)")),
    }
}

fn support_bps(tally: &strangecoin_core::governance::WindowTally) -> u64 {
    if tally.total_work == [0; 4] {
        return 0;
    }
    let scaled = u256_mul_sat(tally.support_work, u256_from_u64(10_000));
    u256_div(scaled, tally.total_work)[0].min(10_000)
}
