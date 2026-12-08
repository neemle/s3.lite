use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_promkit as prom;
use std::sync::LazyLock;

pub static SRV_VERSION_INFO: LazyLock<prom::GaugeVec> = LazyLock::new(|| {
    prom::GaugeVec::new(
        prom::Opts::new("version_info", "Version of current s3.lite server instance").namespace(SRV_NAMESPACE.get()),
        // current version, commit-id of the current version
        &["version", "commit"],
    )
    .expect("version_info gauge")
});

pub const HEAL_METRICS_NAMESPACE: &str = "self_heal";

pub const S3_NAMESPACE: &str = "s3";

pub const BUCKET_NAMESPACE: &str = "bucket";

pub static SRV_NAMESPACE: Ident = Ident::name("");

pub const DISK_NAMESPACE: &str = "disk";

pub const INTER_NODE_NAMESPACE: &str = "internode";

/// The content type of the Prometheus text exposition.
pub const METRICS_CONTENT_TYPE: &str = prom::TEXT_CONTENT_TYPE;
