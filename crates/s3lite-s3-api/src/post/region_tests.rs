//! A browser form signed for another region than the one of the site: the original server collects the statistics around
//! the handler and checks the region inside it, so the refused request is counted.
use super::tests::form;
use super::*;
use crate::s3::Adapter;
use s3s::S3;

#[tokio::test]
async fn a_form_for_the_wrong_region_is_refused_and_counted_like_in_the_original() {
    let (request, ..) = form(&[("x-amz-credential", "fixture-root/20261130/us-east-1/s3/aws4_request")]);
    let state = Prepared::of(&request.extensions).state;
    state.cells.cfg.site.write().region = "eu-west-1".into();

    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AuthorizationHeaderMalformed);
    // In flight until the response ends, which is where the totals and the error counters take it.
    assert_eq!(state.tele.http_stats.current_s3_requests.get_value("PostPolicyBucket"), 1);
}
