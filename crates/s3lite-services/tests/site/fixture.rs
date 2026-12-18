//! What the site replication tests share: linked sites and the way the handlers drive them.
use s3lite_services::cmd::site_replication_system;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectLayer, SrBucketDelete};
use s3lite_services::admin_types::{ReplicateAddStatus, SRAddOptions};
use s3lite_services::cmd::SiteReplicationSys;
use s3lite_testkit::site_pair::{SiteNode, two_sites};

pub use s3lite_services::admin_types::{REPLICATE_ADD_STATUS_PARTIAL as STATUS_PARTIAL, REPLICATE_ADD_STATUS_SUCCESS as STATUS_SUCCESS};

pub struct Linked {
    pub first: SiteNode,
    pub second: SiteNode,
    pub status: ReplicateAddStatus,
}

/// The site replication system of a site.
pub fn system(site: &SiteNode) -> &SiteReplicationSys {
    site_replication_system(&site.server.app.repl)
}

/// Two sites, `site-a` (the one the add request goes to) and `site-b`, linked.
pub async fn linked(tag: &str) -> Linked {
    let (first, second) = two_sites(tag).await;
    let status = add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    Linked { first, second, status }
}

/// What the admin handler does for an add request to `site`: the sites are named `site-a`, `site-b`, ... in the order given.
pub async fn add_sites(site: &SiteNode, sites: &[&SiteNode], options: SRAddOptions) -> ReplicateAddStatus {
    try_add_sites(site, sites, options).await.expect("add peer clusters")
}

pub async fn try_add_sites(site: &SiteNode, sites: &[&SiteNode], options: SRAddOptions) -> anyhow::Result<ReplicateAddStatus> {
    let app = site.server.app;
    let named = sites.iter().enumerate().map(|(index, member)| member.peer_site(&format!("site-{}", char::from(b'a' + u8::try_from(index).unwrap())))).collect();
    app.repl.site_replication_sys.add_peer_clusters(&app.repl, named, options).await
}

/// What the S3 handler of a bucket creation does: the bucket is made locally, then the hook tells the peers.
pub async fn make_bucket(site: &SiteNode, bucket: &str, options: MakeBucketOptions) -> anyhow::Result<()> {
    site.server.objects().make_bucket(&Ctx::background(), bucket, options.clone()).await.expect("bucket");
    system(site).make_bucket_hook(bucket, options).await
}

/// What the S3 handler of a bucket delete does locally: the bucket goes and the delete is recorded for the peers.
pub async fn delete_bucket(site: &SiteNode, bucket: &str) {
    let scope = system(site).bucket_delete_scope().await.expect("the site group of the delete");
    let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, sr_delete: Some(SrBucketDelete::local(scope)), ..Default::default() };
    site.server.objects().delete_bucket(&Ctx::background(), bucket, options).await.expect("the empty bucket is deleted");
}

/// The RPC client of a site as one of its peers has it (the root account of the site).
pub fn rpc(site: &SiteNode) -> s3lite_sitepb::Rpc {
    let host_port = site.endpoint().trim_start_matches("http://").to_string();
    s3lite_sitepb::dial(&host_port, false, None, s3lite_testkit::services_server::ROOT_ACCESS_KEY, s3lite_testkit::services_server::ROOT_SECRET_KEY).expect("rpc client")
}

/// Two of the four drives of the site are gone: it still reads, but it cannot write any more.
pub fn lose_write_quorum(site: &SiteNode) {
    for path in site.server.app.cells.rt.endpoints.read().local_disks_paths().iter().take(2) {
        std::fs::remove_dir_all(path).unwrap();
    }
}
