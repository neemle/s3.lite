//! More corners of the service core: arguments and headers that are wrong, answers that are no answers, and a client of a site
//! that cannot be made.
use super::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn head_of(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::GET, &target.parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false)
}

#[test]
fn a_bucket_with_a_name_that_is_no_name_fails_the_arguments_of_an_object() {
    assert!(check_object_args(&Ctx::background(), &SysDirs::standard(), "B", "object").is_err());
}

#[test]
fn the_realtime_metrics_of_a_peer_that_are_no_metrics_are_not_read() {
    assert!(serde_json::from_str::<RealtimeMetrics>("[1, 2").is_err());
}

#[test]
fn volumes_that_are_not_found_everywhere_are_all_the_buckets_not_found() {
    let missing = || Some(anyhow::Error::new(StorageError::VolumeNotFound));
    assert!(is_all_buckets_not_found(&[missing(), missing()]));
    assert!(!is_all_buckets_not_found(&[missing(), None]));
    assert!(!is_all_buckets_not_found(&[]));
}

#[tokio::test]
async fn the_options_of_a_request_with_a_wrong_key_or_a_wrong_flag_are_not_made() {
    let state = app();
    let ctx = Ctx::background();
    let half_a_key = head_of("/b/o", &[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256")]);
    assert!(get_default_opts(&half_a_key.headers, None).is_err());
    assert!(get_opts(&state.buckets, &ctx, &half_a_key, "b", "o").await.is_err());

    let wrong_flag = head_of("/b/o", &[(xhttp::SRV_CHECK_DM_REPLICATION_READY.get(), "perhaps")]);
    assert!(get_opts(&state.buckets, &ctx, &wrong_flag, "b", "o").await.is_err());
}

#[tokio::test]
async fn a_site_is_dialed_with_the_root_certificates_of_the_server_and_a_host_that_is_no_host_is_not() {
    let state = AppState::new();
    state.cells.rt.root_c_as.svc_set(Some(std::sync::Arc::new(vec![vec![1u8, 2, 3]])));
    let state: &'static AppState = Box::leak(Box::new(state));

    let secure = SiteClient::dial(SrDeps::of(state), "https", "127.0.0.1:9", "access", "secret");
    assert_eq!(secure.expect("a client that connects when it is used").endpoint(), "https://127.0.0.1:9");
    assert!(SiteClient::dial(SrDeps::of(state), "http", "not a host", "access", "secret").is_err());
}
