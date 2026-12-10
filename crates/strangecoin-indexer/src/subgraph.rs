//! Declarative custom-subgraph mapping (S4-core-P07).
//!
//! TOML only: `contract` → `event` (topic0) → `entity` with a fixed set of
//! field transforms. No arbitrary code, no WASM, no evaluation — safety and
//! determinism by construction (V-21).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SubgraphError {
    #[error("invalid mapping TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("mapping file {path}: {source}")]
    File {
        path: String,
        #[source]
        source: Box<SubgraphError>,
    },
    #[error("mapping file {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("rule {rule}: {field} must not be empty")]
    EmptyField { rule: usize, field: &'static str },
    #[error("rule {rule}: event must be 64 lowercase hex chars, got {event}")]
    InvalidEvent { rule: usize, event: String },
    #[error("rule {rule}: entity must not be empty or contain NUL/whitespace: {entity}")]
    InvalidEntity { rule: usize, entity: String },
    #[error("duplicate mapping rule for contract {contract} event {event}")]
    DuplicateRule { contract: String, event: String },
    #[error("field {field}: topic index {index} out of range")]
    TopicOutOfRange { field: String, index: usize },
    #[error("field {field}: data range {offset}..{end} out of range")]
    DataOutOfRange {
        field: String,
        offset: usize,
        end: usize,
    },
}

/// One mapping document (a `.toml` file).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SubgraphMappingFile {
    #[serde(default)]
    pub rules: Vec<MappingRule>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MappingRule {
    /// Emitting contract (bech32 address, compared exactly).
    pub contract: String,
    /// Event signature/topic0 as lowercase hex.
    pub event: String,
    /// Target entity name (used as the GraphQL entity prefix).
    pub entity: String,
    /// Deterministic field transforms, sorted by name.
    #[serde(default)]
    pub fields: BTreeMap<String, FieldSource>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FieldSource {
    Topic { index: usize },
    Data { offset: usize, len: usize },
    Literal { value: String },
}

impl SubgraphMappingFile {
    pub fn parse(input: &str) -> Result<Self, SubgraphError> {
        let mapping: Self = toml::from_str(input)?;
        for (index, rule) in mapping.rules.iter().enumerate() {
            if rule.contract.is_empty() {
                return Err(SubgraphError::EmptyField {
                    rule: index,
                    field: "contract",
                });
            }
            if rule.event.len() != 64
                || !rule
                    .event
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Err(SubgraphError::InvalidEvent {
                    rule: index,
                    event: rule.event.clone(),
                });
            }
            if rule.entity.is_empty()
                || rule
                    .entity
                    .chars()
                    .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\0')
            {
                return Err(SubgraphError::InvalidEntity {
                    rule: index,
                    entity: rule.entity.clone(),
                });
            }
            for (field, source) in &rule.fields {
                match source {
                    FieldSource::Topic { index } => {
                        if *index >= 4 {
                            return Err(SubgraphError::TopicOutOfRange {
                                field: field.clone(),
                                index: *index,
                            });
                        }
                    }
                    FieldSource::Data { offset, len } => {
                        // Bounded at runtime by the caller too; the parser
                        // only rejects absurd declarations (16 KiB log cap).
                        if offset.saturating_add(*len) > 16 * 1024 || *len > 1024 {
                            return Err(SubgraphError::DataOutOfRange {
                                field: field.clone(),
                                offset: *offset,
                                end: offset.saturating_add(*len),
                            });
                        }
                    }
                    FieldSource::Literal { .. } => {}
                }
            }
        }
        Ok(mapping)
    }

    /// Produce a deterministic entity row for a log. Returns the first
    /// matching rule (file order); no rule → `None`.
    pub fn transform(
        &self,
        contract: &str,
        topic0: &str,
        topics: &[[u8; 32]],
        data: &[u8],
    ) -> Option<(String, serde_json::Value)> {
        let rule = self
            .rules
            .iter()
            .find(|rule| rule.contract == contract && rule.event == topic0)?;
        let mut entity = BTreeMap::new();
        for (name, source) in &rule.fields {
            let value = match source {
                FieldSource::Topic { index } => {
                    let topic = topics.get(*index)?;
                    serde_json::Value::String(hex::encode(topic))
                }
                FieldSource::Data { offset, len } => {
                    let end = offset.saturating_add(*len);
                    let slice = data.get(*offset..end)?;
                    serde_json::Value::String(hex::encode(slice))
                }
                FieldSource::Literal { value } => serde_json::Value::String(value.clone()),
            };
            entity.insert(name.clone(), value);
        }
        Some((
            rule.entity.clone(),
            serde_json::Value::Object(entity.into_iter().collect()),
        ))
    }
}

/// Load mapping files at startup. Explicit files and directories (all
/// `*.toml` inside, sorted) are accepted; no glob crate and no wall clock.
/// Every file is parsed and validated before the indexer is allowed to run,
/// so a bad declaration can never produce a partially installed mapping.
pub fn load_subgraph_mappings(
    paths: &[PathBuf],
) -> Result<Vec<SubgraphMappingFile>, SubgraphError> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).map_err(|source| SubgraphError::Io {
                path: path.display().to_string(),
                source,
            })? {
                let file = entry.map_err(|source| SubgraphError::Io {
                    path: path.display().to_string(),
                    source,
                })?;
                let file = file.path();
                if file.extension().is_some_and(|ext| ext == "toml") {
                    files.push(file);
                }
            }
        } else {
            files.push(path.clone());
        }
    }
    files.sort();
    files.dedup();
    let mut mappings = Vec::new();
    for file in files {
        let display = file.display().to_string();
        let input = std::fs::read_to_string(&file).map_err(|source| SubgraphError::Io {
            path: display.clone(),
            source,
        })?;
        let mapping = SubgraphMappingFile::parse(&input).map_err(|source| SubgraphError::File {
            path: display,
            source: Box::new(source),
        })?;
        mappings.push(mapping);
    }
    validate_distinct_rules(&mappings)?;
    Ok(mappings)
}

/// Reject ambiguous rules across every loaded file: `transform` returns the
/// first match in load order, so two identical `(contract, event)` entries
/// would hide a configuration mistake.
fn validate_distinct_rules(mappings: &[SubgraphMappingFile]) -> Result<(), SubgraphError> {
    let mut seen = BTreeSet::new();
    for mapping in mappings {
        for rule in &mapping.rules {
            let key = (rule.contract.clone(), rule.event.clone());
            if !seen.insert(key) {
                return Err(SubgraphError::DuplicateRule {
                    contract: rule.contract.clone(),
                    event: rule.event.clone(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPPING: &str = r#"
        [[rules]]
        contract = "sc1contract"
        event = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        entity = "TransferEntity"

        [rules.fields."from"]
        op = "topic"
        index = 1

        [rules.fields."payload"]
        op = "data"
        offset = 0
        len = 4

        [rules.fields."kind"]
        op = "literal"
        value = "transfer"
    "#;

    #[test]
    fn mapping_is_declarative_and_deterministic() {
        let mapping = SubgraphMappingFile::parse(MAPPING).expect("valid mapping");
        let topic0 = [0xaa; 32];
        let from = [0xbb; 32];
        let (entity, row) = mapping
            .transform(
                "sc1contract",
                &hex::encode(topic0),
                &[topic0, from],
                &[1, 2, 3, 4, 5],
            )
            .expect("matching rule");
        assert_eq!(entity, "TransferEntity");
        assert_eq!(row["from"], serde_json::json!(hex::encode([0xbb; 32])));
        assert_eq!(row["payload"], serde_json::json!("01020304"));
        assert_eq!(row["kind"], serde_json::json!("transfer"));
        assert_eq!(
            mapping.transform("other", &hex::encode(topic0), &[], &[]),
            None
        );
    }

    #[test]
    fn mapping_rejects_out_of_range_declarations() {
        let bad = MAPPING.replace("index = 1", "index = 9");
        assert!(matches!(
            SubgraphMappingFile::parse(&bad),
            Err(SubgraphError::TopicOutOfRange { .. })
        ));
    }

    #[test]
    fn mapping_rejects_malformed_and_ambiguous_declarations() {
        assert!(matches!(
            SubgraphMappingFile::parse(&MAPPING.replace("sc1contract", "")),
            Err(SubgraphError::EmptyField { .. })
        ));
        assert!(matches!(
            SubgraphMappingFile::parse(&MAPPING.replace("aaaaaaaa", "AAAAAAAA")),
            Err(SubgraphError::InvalidEvent { .. })
        ));
        assert!(matches!(
            SubgraphMappingFile::parse(&MAPPING.replace("TransferEntity", "")),
            Err(SubgraphError::InvalidEntity { .. })
        ));
        let dir = tempfile::tempdir().expect("temp dir");
        for name in ["one.toml", "two.toml"] {
            std::fs::write(dir.path().join(name), MAPPING).expect("mapping file");
        }
        assert!(matches!(
            load_subgraph_mappings(&[dir.path().to_path_buf()]),
            Err(SubgraphError::DuplicateRule { .. })
        ));
        assert!(matches!(
            SubgraphMappingFile::parse(&MAPPING.replace("op = \"topic\"", "op = \"run_code\"")),
            Err(SubgraphError::Toml(_))
        ));
    }

    #[test]
    fn loader_reads_directory_deterministically_and_fails_closed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let event = "bb".repeat(32);
        for (name, contract) in [("b.toml", "sc1b"), ("a.toml", "sc1a")] {
            let body = MAPPING
                .replace("sc1contract", contract)
                .replace(&"a".repeat(64), &event);
            std::fs::write(dir.path().join(name), body).expect("mapping file");
        }
        let mappings = load_subgraph_mappings(&[dir.path().to_path_buf()]).expect("mappings");
        assert_eq!(mappings.len(), 2);
        assert_eq!(mappings[0].rules[0].contract, "sc1a");
        assert_eq!(mappings[1].rules[0].contract, "sc1b");

        std::fs::write(dir.path().join("bad.toml"), "not a mapping").expect("bad file");
        assert!(matches!(
            load_subgraph_mappings(&[dir.path().to_path_buf()]),
            Err(SubgraphError::File { .. })
        ));
        assert!(matches!(
            load_subgraph_mappings(&[dir.path().join("missing.toml")]),
            Err(SubgraphError::Io { .. })
        ));
    }
}
