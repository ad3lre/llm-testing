use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use luma_core::cancel::{race_cancel, wait_for_cancel};

#[tokio::test]
async fn wait_for_cancel_returns_when_flag_set() {
    let cancel = AtomicBool::new(false);
    let flag = Arc::new(AtomicBool::new(false));
    let c = flag.clone();
    let handle = tokio::spawn(async move {
        wait_for_cancel(&c).await;
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!handle.is_finished());
    flag.store(true, Ordering::Relaxed);
    tokio::time::timeout(Duration::from_secs(1), handle)
        .await
        .expect("timed out")
        .expect("join");
    let _ = cancel;
}

#[tokio::test]
async fn race_cancel_returns_none_when_cancelled_first() {
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        c.store(true, Ordering::Relaxed);
    });
    let result = race_cancel(cancel, async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        42
    })
    .await;
    assert!(result.is_none());
}

#[tokio::test]
async fn race_cancel_returns_value_when_finishes_first() {
    let cancel = Arc::new(AtomicBool::new(false));
    let result = race_cancel(cancel, async { 7 }).await;
    assert_eq!(result, Some(7));
}
