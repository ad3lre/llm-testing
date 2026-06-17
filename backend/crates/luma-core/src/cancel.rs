//! Cooperative cancellation helpers for long-running pipeline stages.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Returns once `cancel` is set.
pub async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Run `fut` but return `None` if `cancel` is signaled first.
pub async fn race_cancel<T>(
    cancel: Arc<AtomicBool>,
    fut: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        _ = wait_for_cancel(&cancel) => None,
        value = fut => Some(value),
    }
}
