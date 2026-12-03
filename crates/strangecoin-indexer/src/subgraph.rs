//! Declarative custom-subgraph mapping (S4-core-P07).
//!
//! TOML only: `contract` → `event` (topic0) → `entity` with a fixed set of
//! field transforms. No arbitrary code, no WASM, no evaluation — safety and
//! determinism by construction (V-21).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SubgraphError {
    #[error("invalid mapping TOML: {0}")]
    Toml(#[from] toml::de::Error),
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
        for rule in &mapping.rules {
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
}
