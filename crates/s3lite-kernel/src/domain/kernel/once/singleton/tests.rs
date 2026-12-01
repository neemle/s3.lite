use super::new_singleton;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[tokio::test]
async fn duplicate_initialization_preserves_the_published_value() {
    let slot = new_singleton::<str>();
    let original: Arc<str> = Arc::from("running replication pool");
    assert!(!slot.is_set());
    assert!(slot.get_non_blocking().is_none());
    let waiting = slot.get_value();
    tokio::pin!(waiting);
    assert!(futures::poll!(&mut waiting).is_pending());
    slot.set(Some(original.clone()));
    assert!(slot.is_set());
    assert!(Arc::ptr_eq(&waiting.await.unwrap(), &original));

    let failure = catch_unwind(AssertUnwindSafe(|| slot.set(Some(Arc::from("duplicate replication pool")))));
    assert!(failure.is_err());
    assert!(Arc::ptr_eq(&slot.get_non_blocking().unwrap(), &original));
    assert!(Arc::ptr_eq(&slot.get_value().await.unwrap(), &original));
}
