//! A bucket whose metadata the server failed to load has no rules it can trust: its answers carry no CORS headers, and a preflight
//! is answered empty, whatever the global policy says.
use crate::tests::faults::bucket_failing::{prepare, site};
use s3lite_services::cmd::HubAny;
use crate::tests::faults::start::Start;
use crate::tests::{Req, run};

#[test]
fn a_bucket_whose_metadata_failed_to_load_answers_without_cors_headers() {
    run(async {
        let site = site().await;
        let gateway = site.gateway;
        let name = gateway.bucket_name("cors-unavailable");
        prepare(gateway, &name, Start::Versioned).await;
        let metadata = gateway.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        metadata.remove_entries(std::slice::from_ref(&name));
        for method in ["get_object_n_info", "get_object_info", "get_bucket_info", "get_object_info_volume", "list_buckets"] {
            site.faulty.fail(method);
        }
        // A bucket that is not resident and never failed to load is a bucket without rules of its own (the global policy
        // applies). The refresh of the metadata that runs in the background meets the failure and notes the bucket as one that
        // failed to load: from then on its answers carry no CORS headers.
        let objects: std::sync::Arc<dyn s3lite_ports::ports::object::ObjectLayer> = site.faulty.clone();
        let metadata_sys = metadata.hub_as_any().downcast_ref::<s3lite_services::cmd::BucketMetadataSys>().expect("the bucket metadata system of the gateway");
        metadata_sys.refresh_bucket(&s3lite_ctx::Ctx::background(), &objects, &name).await;
        for _ in 0..2 {
            let read = Req::get(&format!("{name}/obj")).header("Origin", "https://a.example").send(gateway).await;
            assert!(read.header("access-control-allow-origin").is_empty(), "{}", read.shown());
            let asked = Req::options(&format!("{name}/obj")).anonymous().header("Origin", "https://a.example").header("Access-Control-Request-Method", "GET").send(gateway).await;
            assert!(asked.header("access-control-allow-origin").is_empty(), "{}", asked.shown());
        }
    });
}
