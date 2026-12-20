//! Bounded, height-keyed event history for `subscribe_events` replay and
//! resub-hints (AI-P07, ADR-0029 amendment 13). Pure fold: identical event
//! sequences produce identical pages and cursors; no clock and no RNG.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::McpEvent;

#[derive(Debug, Clone)]
struct HistoryEntry {
    seq: u64,
    height: u64,
    fingerprint: String,
    event: McpEvent,
}

#[derive(Debug)]
pub struct EventHistory {
    cap: usize,
    next_seq: AtomicU64,
    entries: Mutex<VecDeque<HistoryEntry>>,
}

impl EventHistory {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            next_seq: AtomicU64::new(1),
            entries: Mutex::new(VecDeque::with_capacity(cap)),
        }
    }

    pub fn push(&self, event: &McpEvent) {
        self.push_many(std::slice::from_ref(event));
    }

    pub fn push_many(&self, events: &[McpEvent]) {
        let _ = self.push_many_seqs(events);
    }

    /// Push events and return the history sequence id assigned to each one
    /// (deduplicated events reuse the id of the last entry). Streamable HTTP
    /// uses these ids as SSE `id:` values for `Last-Event-ID` resumption.
    pub fn push_many_seqs(&self, events: &[McpEvent]) -> Vec<u64> {
        let Ok(mut entries) = self.entries.lock() else {
            return Vec::new();
        };
        let mut seqs = Vec::with_capacity(events.len());
        for event in events {
            let fingerprint = serde_json::to_string(event).unwrap_or_default();
            if entries.back().map(|last| last.fingerprint.as_str()) == Some(fingerprint.as_str()) {
                seqs.push(entries.back().map(|last| last.seq).unwrap_or(0));
                continue;
            }
            let height = event_height(event);
            let seq = self.next_seq.fetch_add(1, Ordering::SeqCst);
            entries.push_back(HistoryEntry {
                seq,
                height,
                fingerprint,
                event: event.clone(),
            });
            while entries.len() > self.cap {
                entries.pop_front();
            }
            seqs.push(seq);
        }
        seqs
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|e| e.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn page(
        &self,
        from_height: Option<u64>,
        cursor: Option<u64>,
        limit: usize,
    ) -> (Vec<McpEvent>, Option<u64>) {
        let (entries, next) = self.page_entries(from_height, cursor, limit);
        (entries.into_iter().map(|(_, event)| event).collect(), next)
    }

    /// Same as [`Self::page`] but keeps the sequence ids for streamable HTTP
    /// SSE `id:` fields and `Last-Event-ID` replay.
    pub fn page_entries(
        &self,
        from_height: Option<u64>,
        cursor: Option<u64>,
        limit: usize,
    ) -> (Vec<(u64, McpEvent)>, Option<u64>) {
        let entries = match self.entries.lock() {
            Ok(guard) => guard,
            Err(_) => return (Vec::new(), None),
        };
        let mut selected: Vec<&HistoryEntry> = entries
            .iter()
            .filter(|entry| match cursor {
                Some(cursor) => entry.seq >= cursor,
                None => entry.height >= from_height.unwrap_or(0),
            })
            .take(limit)
            .collect();
        let has_more = selected.len() == limit
            && entries.iter().any(|entry| match cursor {
                Some(cursor) => entry.seq >= cursor,
                None => entry.height >= from_height.unwrap_or(0),
            } && !selected.iter().any(|picked| picked.seq == entry.seq));
        let next_cursor = if has_more {
            selected.last().map(|entry| entry.seq.saturating_add(1))
        } else {
            None
        };
        let events = selected
            .drain(..)
            .map(|entry| (entry.seq, entry.event.clone()))
            .collect();
        (events, next_cursor)
    }
}

pub fn event_height(event: &McpEvent) -> u64 {
    match event {
        McpEvent::BlockApplied { height, .. }
        | McpEvent::TxConfirmed { height, .. }
        | McpEvent::EventLog { height, .. }
        | McpEvent::FeeDelta { height, .. }
        | McpEvent::UserOpLifecycle { height, .. }
        | McpEvent::EscrowFeeContext { height, .. } => *height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(height: u64) -> McpEvent {
        McpEvent::BlockApplied {
            height,
            hash: format!("{height:02x}"),
        }
    }

    #[test]
    fn history_is_bounded_and_deduplicates_consecutive_events() {
        let history = EventHistory::new(3);
        history.push_many(&[block(1), block(1), block(2)]);
        assert_eq!(history.len(), 2);
        history.push(&block(3));
        history.push(&block(4));
        assert_eq!(history.len(), 3);
    }

    #[test]
    fn pages_are_byte_stable_and_cursor_advances() {
        let history = EventHistory::new(16);
        history.push_many(&[block(1), block(2), block(3)]);
        let (first, next) = history.page(None, None, 2);
        assert_eq!(first.len(), 2);
        let next = next.expect("more pages");
        let (second, end) = history.page(None, Some(next), 2);
        assert_eq!(second.len(), 1);
        assert_eq!(end, None);
        let (first_again, _) = history.page(None, None, 2);
        assert_eq!(
            serde_json::to_string(&first).unwrap(),
            serde_json::to_string(&first_again).unwrap()
        );
    }

    #[test]
    fn from_height_is_inclusive_and_height_keyed() {
        let history = EventHistory::new(16);
        history.push_many(&[block(1), block(2), block(3)]);
        let (page, _) = history.page(Some(2), None, 8);
        assert_eq!(page.len(), 2);
    }

    #[test]
    fn s5_subscription_events_keep_height_order_and_seq_ids() {
        let history = EventHistory::new(16);
        let events = [
            block(4),
            McpEvent::FeeDelta {
                height: 4,
                base_fee_before: 9,
                base_fee_after: 10,
                suggested_tip: 2,
                fee_market_active: true,
            },
            McpEvent::UserOpLifecycle {
                height: 4,
                hash: "ab".repeat(32),
                state: "submitted".into(),
                sender: None,
                nonce: None,
                reason: None,
            },
            McpEvent::EscrowFeeContext {
                height: 4,
                task_hash: "cd".repeat(32),
                state: "Settled".into(),
                base_fee: 10,
                suggested_tip: 2,
                fee_market_active: true,
            },
        ];
        let seqs = history.push_many_seqs(&events);
        assert_eq!(seqs.len(), 4);
        assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]));
        let (page, next) = history.page_entries(None, Some(seqs[0]), 8);
        assert_eq!(page.len(), 4);
        assert_eq!(next, None);
        assert!(page
            .iter()
            .all(|(seq, event)| event_height(event) == 4 && *seq >= seqs[0]));
        assert_eq!(
            serde_json::to_string(&page).unwrap(),
            serde_json::to_string(&history.page_entries(None, Some(seqs[0]), 8).0).unwrap()
        );
    }
}
