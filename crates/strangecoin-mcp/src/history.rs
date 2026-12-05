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
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        for event in events {
            let fingerprint = serde_json::to_string(event).unwrap_or_default();
            if entries.back().map(|last| last.fingerprint.as_str()) == Some(fingerprint.as_str()) {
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
        }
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
            .map(|entry| entry.event.clone())
            .collect();
        (events, next_cursor)
    }
}

pub fn event_height(event: &McpEvent) -> u64 {
    match event {
        McpEvent::BlockApplied { height, .. }
        | McpEvent::TxConfirmed { height, .. }
        | McpEvent::EventLog { height, .. } => *height,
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
}
