//! A status of the linked sites that is made by hand: what the healing steps decide on, without waiting for a refresh.
use s3lite_services::admin_types::{PeerInfo, SRBucketInfo, SRBucketStatsSummary};
use s3lite_services::cmd::{SrBucketMetaInfo, SrBucketStatsSummary as SiteSummary, SrStatusInfo};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

pub fn id_of(site: &SiteNode) -> String {
    site.server.app.cells.rt.deployment_id()
}

pub fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

/// `secs` from now: what the sites really have was made now, so a state that is to be taken must be later.
pub fn ahead(secs: i64) -> Timestamp {
    Timestamp::from_unix(Timestamp::now().unix() + secs, 0).unwrap()
}

/// What one site reports about the bucket.
pub struct Report {
    pub has_bucket: bool,
    pub marked_deleted: bool,
    pub created: i64,
    pub deleted: i64,
    pub detail: Box<dyn Fn(&mut SRBucketInfo)>,
}

impl Report {
    pub fn live(created: i64) -> Report {
        Report { has_bucket: true, marked_deleted: false, created, deleted: 0, detail: Box::new(|_| {}) }
    }

    pub fn gone(created: i64, deleted: i64) -> Report {
        Report { has_bucket: false, marked_deleted: true, created, deleted, detail: Box::new(|_| {}) }
    }

    pub fn with(self, detail: impl Fn(&mut SRBucketInfo) + 'static) -> Report {
        Report { detail: Box::new(detail), ..self }
    }

    pub fn has(self, has_bucket: bool) -> Report {
        Report { has_bucket, ..self }
    }
}

fn summary(site: &SiteNode, bucket: &str, report: &Report) -> SiteSummary {
    let mut info = SRBucketInfo { bucket: bucket.to_string(), created_at: at(report.created), ..Default::default() };
    if report.deleted != 0 {
        info.deleted_at = at(report.deleted);
    }
    (report.detail)(&mut info);
    SiteSummary {
        sr_bucket_stats_summary: SRBucketStatsSummary { has_bucket: report.has_bucket, bucket_marked_deleted: report.marked_deleted, deployment_id: id_of(site), ..Default::default() },
        meta: SrBucketMetaInfo { sr_bucket_info: info, deployment_id: id_of(site) },
    }
}

/// The status of `bucket` over the sites, each with its report, and the peers `site-a`, `site-b`, ... by deployment id.
pub fn status(bucket: &str, sites: &[(&SiteNode, Report)]) -> SrStatusInfo {
    let mut info = SrStatusInfo::default();
    for (index, (site, report)) in sites.iter().enumerate() {
        let name = format!("site-{}", char::from(b'a' + u8::try_from(index).unwrap()));
        info.sites.insert(id_of(site), PeerInfo { name, deployment_id: id_of(site), ..Default::default() });
        info.bucket_stats.entry(bucket.to_string()).or_default().insert(id_of(site), summary(site, bucket, report));
    }
    info
}

/// A tagging configuration that was set `updated` seconds from now.
pub fn tags(updated: i64) -> impl Fn(&mut SRBucketInfo) {
    use base64::Engine;
    move |info| {
        info.tags = Some(base64::engine::general_purpose::STANDARD.encode("<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>"));
        info.tag_config_updated_at = ahead(updated);
    }
}
