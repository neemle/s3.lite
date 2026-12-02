//! Which entry a heal scan picks when the drives do not agree on one, and what it does when they name none.
use super::entry_healer::EntryHealer;
use crate::admin_types::HEAL_NORMAL_SCAN;
use crate::cmd::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A scan that counts the entries it healed instead of touching a drive.
fn scan(healed: Arc<AtomicUsize>) -> EntryHealer {
    EntryHealer {
        heal_entry: Arc::new(move |_bucket, _entry, _mode| -> futures::future::BoxFuture<'static, Result<()>> {
            let healed = healed.clone();
            Box::pin(async move {
                healed.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        }),
        cancel: Ctx::background(),
        bucket: "reports".into(),
        prefix: "report.csv".into(),
        recursive: false,
        scan_mode: HEAL_NORMAL_SCAN,
    }
}

#[tokio::test]
async fn an_entry_the_drives_never_agree_on_is_still_healed_from_the_first_one_found() {
    let healed = Arc::new(AtomicUsize::new(0));
    let healer = scan(healed.clone());
    let mut entries = MetaCacheEntries(vec![MetaCacheEntry { name: "report.csv".into(), ..Default::default() }]);

    healer.heal_partial(&mut entries).await;

    assert_eq!(healed.load(Ordering::SeqCst), 1, "no quorum does not mean nothing to heal");
}

#[tokio::test]
async fn a_listing_that_named_nothing_heals_nothing() {
    let healed = Arc::new(AtomicUsize::new(0));
    let healer = scan(healed.clone());

    healer.heal_partial(&mut MetaCacheEntries(Vec::new())).await;

    assert_eq!(healed.load(Ordering::SeqCst), 0, "there is no entry to repair");
}