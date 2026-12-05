//! Client construction, presigning, user agent, health check and process wide knobs.
use crate::tests::common::{client, client_with, constant};
use super::fake::{Fake, Resp};
use crate::{Options, to_error_response};

#[test]
fn endpoint_is_split_into_scheme_host_and_path_prefix() {
    let test_s3lite_s3client = crate::new("http://example.com:9000/some/prefix/", Options::<()>::default()).unwrap();
    let endpoint_url = test_s3lite_s3client.endpoint_url();
    assert_eq!((endpoint_url.scheme.as_str(), endpoint_url.host.as_str(), endpoint_url.path.as_str()), ("http", "example.com:9000", "/some/prefix"));
    assert_eq!((endpoint_url.hostname().as_str(), endpoint_url.port().as_str()), ("example.com", "9000"));
    assert_eq!(endpoint_url.string(), "http://example.com:9000/some/prefix");
    // no scheme: derived from Secure
    let plain = crate::new("example.com", Options::<()>::default()).unwrap();
    assert_eq!(plain.endpoint_url().scheme, "http");
    let secure = crate::new("example.com", Options::<()> { secure: true, ..Default::default() }).unwrap();
    assert_eq!(secure.endpoint_url().scheme, "https");
    // options by reference
    let opts = Options::<()> { region: "eu-west-1".into(), ..Default::default() };
    assert!(crate::new("example.com", &opts).is_ok());
    assert!(format!("{plain:?}").contains("example.com"));
}

#[test]
fn a_known_endpoint_gives_the_client_that_new_gives() {
    let known = crate::new_for_known_endpoint("https://example.com:9000/some/prefix/", Options::<()>::default());
    let made = crate::new("https://example.com:9000/some/prefix/", Options::<()>::default()).unwrap();
    assert_eq!(known.endpoint_url().string(), made.endpoint_url().string());
    assert_eq!(known.endpoint_url().string(), "https://example.com:9000/some/prefix");
    // no scheme: derived from Secure, as in `new`
    assert_eq!(crate::new_for_known_endpoint("example.com", Options::<()>::default()).endpoint_url().scheme, "http");
    assert_eq!(crate::new_for_known_endpoint("example.com", Options::<()> { secure: true, ..Default::default() }).endpoint_url().scheme, "https");
}

#[test]
fn empty_endpoint_is_an_error_response() {
    let error = crate::new("  ", Options::<()>::default()).unwrap_err();
    let er = to_error_response(&error);
    assert_eq!((er.code.as_str(), er.status_code, er.message.as_str()), ("InvalidEndpoint", 400, "Endpoint url cannot be empty"));
    assert!(crate::new_core("", Options::<()>::default()).is_err());
    let core = crate::new_core("example.com", Options::<()>::default()).unwrap();
    assert_eq!(core.endpoint_url().host, "example.com", "Core derefs to the client");
}

#[tokio::test]
async fn user_agent_carries_app_info_only_when_complete() {
    let fake = constant(Resp::ok()).await;
    let test_client = client(&fake);
    test_client.bucket_exists(&(), "bucket").await.unwrap();
    let ua = fake.last().header("user-agent").unwrap().to_string();
    assert!(ua.starts_with("s3.lite (") && ua.ends_with("s3client/v7.0.0"), "{}", ua);
    test_client.set_app_info("", "1.0");
    test_client.set_app_info("app", "");
    test_client.bucket_exists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("user-agent").unwrap(), ua);
    test_client.set_app_info("app", "1.0");
    test_client.bucket_exists(&(), "bucket").await.unwrap();
    assert!(fake.last().header("user-agent").unwrap().ends_with("s3client/v7.0.0 app/1.0"));
}

#[tokio::test]
async fn bucket_location_is_looked_up_once_and_cached() {
    let fake = Fake::start(|value| if value.has_query("location") { Resp::xml(200, "<LocationConstraint xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">eu-central-1</LocationConstraint>") } else { Resp::ok() }).await;
    let test_client_with = client_with(&fake, |item| item.region = String::new());
    test_client_with.bucket_exists(&(), "bucket").await.unwrap();
    test_client_with.bucket_exists(&(), "bucket").await.unwrap();
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 3, "one lookup, two HEAD requests: {:?}", reqs.iter().map(|value| &value.target).collect::<Vec<_>>());
    assert_eq!(reqs[0].query_value("location"), Some(""));
    for value in &reqs[1..] {
        assert!(value.header("authorization").unwrap().contains("/eu-central-1/s3/aws4_request"));
    }
    // EU is the legacy name of eu-west-1, an empty constraint means us-east-1
    let eu = Fake::start(|value| if value.has_query("location") { Resp::xml(200, "<LocationConstraint>EU</LocationConstraint>") } else { Resp::ok() }).await;
    client_with(&eu, |item| item.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(eu.last().header("authorization").unwrap().contains("/eu-west-1/"));
    let empty = Fake::start(|value| if value.has_query("location") { Resp::xml(200, "<LocationConstraint/>") } else { Resp::ok() }).await;
    client_with(&empty, |item| item.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(empty.last().header("authorization").unwrap().contains("/us-east-1/"));
    // a lookup failure that is not NoSuchBucket falls back to us-east-1; NoSuchBucket is reported
    let denied = Fake::start(|value| if value.has_query("location") { Resp::error(403, "AccessDenied", "no") } else { Resp::ok() }).await;
    client_with(&denied, |item| item.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(denied.last().header("authorization").unwrap().contains("/us-east-1/"));
    let missing = Fake::start(|_| Resp::error(404, "NoSuchBucket", "gone")).await;
    let ok = client_with(&missing, |item| item.region = String::new()).bucket_exists(&(), "bucket").await;
    assert_eq!(ok.unwrap(), false, "NoSuchBucket from the lookup reads as 'does not exist'");
}

