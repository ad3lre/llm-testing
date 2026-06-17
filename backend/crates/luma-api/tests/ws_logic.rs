//! Unit tests for WebSocket turn-queue semantics (no live socket).

use std::collections::VecDeque;

#[test]
fn pending_queue_is_fifo() {
    let mut q = VecDeque::new();
    q.push_back(vec![1i16]);
    q.push_back(vec![2i16]);
    assert_eq!(q.pop_front().unwrap(), vec![1]);
    assert_eq!(q.pop_front().unwrap(), vec![2]);
    assert!(q.pop_front().is_none());
}

#[test]
fn chained_turns_drain_all_pending() {
    let mut pending = VecDeque::from([vec![1i16], vec![2i16], vec![3i16]]);
    let mut processed = Vec::new();
    while let Some(u) = pending.pop_front() {
        processed.push(u[0]);
    }
    assert_eq!(processed, vec![1, 2, 3]);
}
