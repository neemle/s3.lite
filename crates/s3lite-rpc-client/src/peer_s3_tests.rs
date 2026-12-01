use crate::admin_types::{HealOpts, HealResultItem};
use crate::cmd::*;
use crate::internal::grid;
use crate::rpc_test_support::{endpoint, ok, GridPair, TestHost, PEER};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_rpc_proto::cmd::peer_s3_common::*;
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::endpoint::Node;
use s3lite_types::cmd::{BucketInfo, VolInfo};
use std::sync::Arc;

const BUCKET: &str = "quarterly-archive";

fn bucket_info() -> BucketInfo {
    BucketInfo { name: BUCKET.into(), ..Default::default() }
}

fn remote_error<T>(response: T) -> (T, Option<grid::RemoteErr>) {
    (response, Some(grid::RemoteErr("peer refused the bucket request".into())))
}

fn registered_listing(pair: &GridPair) {
    LIST_BUCKETS_RPC.register_handler(&pair.peer, Arc::new(|options| {
        let mut result = AO_BUCKET_INFO.new();
        if !options.deleted {
            return remote_error(result);
        }
        result.set(Some(vec![bucket_info()]));
        ok(result)
    }), &[]).unwrap();
    HEAD_BUCKET_RPC.register_handler(&pair.peer, Arc::new(|request| {
        let name = request.get_value(PEER_S3_BUCKET);
        if name != BUCKET {
            return remote_error(VolInfo::default());
        }
        assert_eq!(request.get_value(PEER_S3_BUCKET_DELETED), "true");
        ok(VolInfo { name, ..Default::default() })
    }), &[]).unwrap();
}

fn registered_mutations(pair: &GridPair) {
    HEAL_BUCKET_RPC.register_handler(&pair.peer, Arc::new(|request| {
        let mut result = ADMIN_TYPES_HEAL_RESULT_ITEM.new_json();
        if request.get_value(PEER_S3_BUCKET) != BUCKET {
            return remote_error(result);
        }
        assert_eq!(request.get_value(PEER_S3_BUCKET_DELETED), "true");
        assert_eq!(request.get_value(PEER_S3_BUCKET_DRY_RUN), "true");
        result.set(Some(Box::new(HealResultItem { bucket: BUCKET.into(), ..Default::default() })));
        ok(result)
    }), &[]).unwrap();
    for (handler, force_key) in [(&*MAKE_BUCKET_RPC, PEER_S3_BUCKET_FORCE_CREATE), (&*DELETE_BUCKET_RPC, PEER_S3_BUCKET_FORCE_DELETE)] {
        handler.register_handler(&pair.peer, Arc::new(move |request| {
            if request.get_value(PEER_S3_BUCKET) != BUCKET {
                return remote_error(grid::new_no_payload());
            }
            assert_eq!(request.get_value(force_key), "true");
            ok(grid::new_no_payload())
        }), &[]).unwrap();
    }
}

fn remote(pair: &GridPair, grid_host: &str) -> Arc<dyn PeerS3Client> {
    let host = Arc::new(TestHost { grid: pair.client.clone(), transport: None });
    new_peer_s3_client(Node { url: endpoint().url, grid_host: grid_host.into(), ..Default::default() }, host)
}

#[tokio::test]
async fn the_bucket_port_queries_the_named_peer_and_propagates_replies() {
    let pair = GridPair::connected().await;
    registered_listing(&pair);
    let client = remote(&pair, PEER);
    let options = BucketOptions { deleted: true, ..Default::default() };
    assert_eq!(client.list_buckets(&pair.ctx, options.clone()).await.unwrap()[0].name, BUCKET);
    assert!(client.list_buckets(&pair.ctx, BucketOptions::default()).await.is_err());
    assert_eq!(client.get_bucket_info(&pair.ctx, BUCKET, options.clone()).await.unwrap().name, BUCKET);
    assert!(client.get_bucket_info(&pair.ctx, "unknown-bucket", options).await.is_err());
    client.set_pools(vec![3, 1]);
    assert_eq!(client.get_pools(), vec![3, 1]);
}

#[tokio::test]
async fn bucket_mutations_send_dry_run_and_force_options_and_preserve_peer_errors() {
    let pair = GridPair::connected().await;
    registered_mutations(&pair);
    let client = remote(&pair, PEER);
    let opts = HealOpts { remove: true, dry_run: true, ..Default::default() };
    let result = client.heal_bucket(&pair.ctx, BUCKET, opts.clone()).await.unwrap();
    assert_eq!(result.bucket, BUCKET);
    assert!(client.heal_bucket(&pair.ctx, "unknown-bucket", opts).await.is_err());
    let make = MakeBucketOptions { force_create: true, ..Default::default() };
    client.make_bucket(&pair.ctx, BUCKET, make.clone()).await.unwrap();
    assert!(client.make_bucket(&pair.ctx, "unknown-bucket", make).await.is_err());
    let delete = DeleteBucketOptions { force: true, ..Default::default() };
    client.delete_bucket(&pair.ctx, BUCKET, delete.clone()).await.unwrap();
    assert!(client.delete_bucket(&pair.ctx, "unknown-bucket", delete).await.is_err());
}

#[tokio::test]
async fn an_unknown_peer_skips_bucket_mutations_and_returns_no_bucket_information() {
    let pair = GridPair::connected().await;
    let client = remote(&pair, "http://retired-peer.example:9000");
    let ctx = Ctx::background();
    assert!(client.list_buckets(&ctx, BucketOptions::default()).await.is_err());
    assert!(client.get_bucket_info(&ctx, BUCKET, BucketOptions::default()).await.unwrap().name.is_empty());
    assert_eq!(client.heal_bucket(&ctx, BUCKET, HealOpts::default()).await.unwrap(), HealResultItem::default());
    client.make_bucket(&ctx, BUCKET, MakeBucketOptions::default()).await.unwrap();
    client.delete_bucket(&ctx, BUCKET, DeleteBucketOptions::default()).await.unwrap();
}
