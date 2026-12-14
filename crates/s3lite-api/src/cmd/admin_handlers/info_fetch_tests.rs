//! A probe of the Kubernetes version that cannot even be asked.
use super::get_kubernetes_info;
use s3lite_ctx::Ctx;

#[tokio::test]
async fn a_kubernetes_endpoint_that_is_no_address_is_reported_as_the_error_of_the_probe() {
    let info = get_kubernetes_info(&Ctx::background(), &"http://[".to_string()).await;

    assert!(!info.error.is_empty());
    assert!(info.major.is_empty());
}
