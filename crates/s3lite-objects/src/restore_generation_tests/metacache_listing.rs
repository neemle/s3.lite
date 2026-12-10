use super::*;
use crate::metacache_set::MetaCacheRPC;
use s3lite_service_core::cmd::NoPeers;

fn listing_set() -> Arc<ErasureObjects> {
    listing_set_with_drives().0
}

fn listing_set_with_drives() -> (Arc<ErasureObjects>, Vec<Arc<drive::MetadataDrive>>) {
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    set.deps.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    (Arc::new(set), drives)
}

fn options() -> ListPathOptions {
    ListPathOptions {
        bucket: "reports".into(),
        id: "reports-listing".into(),
        recursive: true,
        include_directories: true,
        create: true,
        limit: -1,
        ..Default::default()
    }
}

async fn store_listing(set: &Arc<ErasureObjects>, options: &ListPathOptions, names: &[&str], block_size: usize) {
    let ctx = Ctx::background();
    let peer = set.deps.metacache.local_peer();
    let cache = peer.get_metacache_listing(&ctx, options.clone()).await.unwrap();
    let listing = Arc::new(MetaCacheRPC::new(options.clone(), cache, peer, ctx.clone()));
    let (send, receive) = tokio::sync::mpsc::channel(block_size);
    let feed = async {
        for name in names {
            send.send(MetaCacheEntry {
                name: (*name).into(),
                ..Default::default()
            })
            .await
            .unwrap();
        }
        drop(send);
    };
    let (saved, ()) = tokio::join!(set.save_meta_cache_stream(&ctx, &listing, receive), feed);
    saved.unwrap();
    assert!(ctx.err().is_some());
    assert!(listing.get_err().await.is_none());
}

mod cache_listing_tests;
mod block_cache_tests;
