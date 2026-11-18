//! Client construction, presigning, user agent, health check and process wide knobs.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, Client, Options, to_error_response};
use std::time::Duration;

#[test]
fn endpoint_is_split_into_scheme_host_and_path_prefix() {
    let c = s3lite_s3client::new("http://example.com:9000/some/prefix/", Options::<()>::default()).unwrap();
    let u = c.endpoint_url();
    assert_eq!((u.scheme.as_str(), u.host.as_str(), u.path.as_str()), ("http", "example.com:9000", "/some/prefix"));
    assert_eq!((u.hostname().as_str(), u.port().as_str()), ("example.com", "9000"));
    assert_eq!(u.string(), "http://example.com:9000/some/prefix");
    // no scheme: derived from Secure
    let plain = s3lite_s3client::new("example.com", Options::<()>::default()).unwrap();
    assert_eq!(plain.endpoint_url().scheme, "http");
    let secure = s3lite_s3client::new("example.com", Options::<()> { secure: true, ..Default::default() }).unwrap();
    assert_eq!(secure.endpoint_url().scheme, "https");
    // options by reference
    let opts = Options::<()> { region: "eu-west-1".into(), ..Default::default() };
    assert!(s3lite_s3client::new("example.com", &opts).is_ok());
    assert!(format!("{plain:?}").contains("example.com"));
    assert!(Client::default().endpoint_url().host.is_empty());
}

#[test]
fn empty_endpoint_is_an_error_response() {
    let e = s3lite_s3client::new("  ", Options::<()>::default()).unwrap_err();
    let er = to_error_response(&e);
    assert_eq!((er.code.as_str(), er.status_code, er.message.as_str()), ("InvalidEndpoint", 400, "Endpoint url cannot be empty"));
    assert_eq!(er.error(), "Endpoint url cannot be empty");
    assert!(s3lite_s3client::new_core("", Options::<()>::default()).is_err());
    let core = s3lite_s3client::new_core("example.com", Options::<()>::default()).unwrap();
    assert_eq!(core.endpoint_url().host, "example.com", "Core derefs to the client");
}

#[tokio::test]
async fn user_agent_carries_app_info_only_when_complete() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.bucket_exists(&(), "bucket").await.unwrap();
    let ua = fake.last().header("user-agent").unwrap().to_string();
    assert!(ua.starts_with("s3.lite (") && ua.ends_with("s3client/v7.0.0"), "{}", ua);
    c.set_app_info("", "1.0");
    c.set_app_info("app", "");
    c.bucket_exists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("user-agent").unwrap(), ua);
    c.set_app_info("app", "1.0");
    c.bucket_exists(&(), "bucket").await.unwrap();
    assert!(fake.last().header("user-agent").unwrap().ends_with("s3client/v7.0.0 app/1.0"));
}

#[tokio::test]
async fn bucket_location_is_looked_up_once_and_cached() {
    let fake = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">eu-central-1</LocationConstraint>") } else { Resp::ok() }).await;
    let c = client_with(&fake, |o| o.region = String::new());
    c.bucket_exists(&(), "bucket").await.unwrap();
    c.bucket_exists(&(), "bucket").await.unwrap();
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 3, "one lookup, two HEAD requests: {:?}", reqs.iter().map(|r| &r.target).collect::<Vec<_>>());
    assert_eq!(reqs[0].q("location"), Some(""));
    for r in &reqs[1..] {
        assert!(r.header("authorization").unwrap().contains("/eu-central-1/s3/aws4_request"));
    }
    // EU is the legacy name of eu-west-1, an empty constraint means us-east-1
    let eu = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint>EU</LocationConstraint>") } else { Resp::ok() }).await;
    client_with(&eu, |o| o.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(eu.last().header("authorization").unwrap().contains("/eu-west-1/"));
    let empty = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint/>") } else { Resp::ok() }).await;
    client_with(&empty, |o| o.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(empty.last().header("authorization").unwrap().contains("/us-east-1/"));
    // a lookup failure that is not NoSuchBucket falls back to us-east-1; NoSuchBucket is reported
    let denied = Fake::start(|r| if r.has_query("location") { Resp::error(403, "AccessDenied", "no") } else { Resp::ok() }).await;
    client_with(&denied, |o| o.region = String::new()).bucket_exists(&(), "bucket").await.unwrap();
    assert!(denied.last().header("authorization").unwrap().contains("/us-east-1/"));
    let missing = Fake::start(|_| Resp::error(404, "NoSuchBucket", "gone")).await;
    let ok = client_with(&missing, |o| o.region = String::new()).bucket_exists(&(), "bucket").await;
    assert_eq!(ok.unwrap(), false, "NoSuchBucket from the lookup reads as 'does not exist'");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_check_marks_the_client_offline_and_recovers() {
    // reserve a port nobody listens on
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let address = format!("127.0.0.1:{port}");
    let c = s3lite_s3client::new(&address, Options::<()> { creds: credentials::new_static_v4(AK, SK, ""), max_retries: 1, ..Default::default() }).unwrap();
    assert!(c.is_online() && !c.is_offline(), "unknown health counts as online");
    assert!(c.health_check(Duration::from_millis(500)).is_err());
    let stop = c.health_check(Duration::from_secs(1)).unwrap();
    assert!(c.is_online());
    let again = c.health_check(Duration::from_secs(1)).unwrap();
    again(); // the second registration is a no-op
    assert!(c.bucket_exists(&(), "bucket").await.is_err());
    assert!(c.is_offline(), "a refused connection marks the client offline");
    // the endpoint comes back: the probe flips the client online again
    let _fake = Fake::start_on(&address, |_| Resp::ok()).await;
    let mut online = false;
    for _ in 0..40 {
        if c.is_online() {
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(online, "client did not recover");
    stop();
    assert!(!c.is_offline());
}
