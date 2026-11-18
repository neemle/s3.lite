//! Client construction, presigning, user agent, health check and process wide knobs.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, Client, Options, ToErrorResponse};
use std::time::Duration;

#[test]
fn endpoint_is_split_into_scheme_host_and_path_prefix() {
    let c = s3lite_s3client::New("http://example.com:9000/some/prefix/", Options::<()>::default()).unwrap();
    let u = c.EndpointURL();
    assert_eq!((u.Scheme.as_str(), u.Host.as_str(), u.Path.as_str()), ("http", "example.com:9000", "/some/prefix"));
    assert_eq!((u.Hostname().as_str(), u.Port().as_str()), ("example.com", "9000"));
    assert_eq!(u.String(), "http://example.com:9000/some/prefix");
    // no scheme: derived from Secure
    let plain = s3lite_s3client::New("example.com", Options::<()>::default()).unwrap();
    assert_eq!(plain.EndpointURL().Scheme, "http");
    let secure = s3lite_s3client::New("example.com", Options::<()> { Secure: true, ..Default::default() }).unwrap();
    assert_eq!(secure.EndpointURL().Scheme, "https");
    // options by reference
    let opts = Options::<()> { Region: "eu-west-1".into(), ..Default::default() };
    assert!(s3lite_s3client::New("example.com", &opts).is_ok());
    assert!(format!("{plain:?}").contains("example.com"));
    assert!(Client::default().EndpointURL().Host.is_empty());
}

#[test]
fn empty_endpoint_is_an_error_response() {
    let e = s3lite_s3client::New("  ", Options::<()>::default()).unwrap_err();
    let er = ToErrorResponse(&e);
    assert_eq!((er.Code.as_str(), er.StatusCode, er.Message.as_str()), ("InvalidEndpoint", 400, "Endpoint url cannot be empty"));
    assert_eq!(er.Error(), "Endpoint url cannot be empty");
    assert!(s3lite_s3client::NewCore("", Options::<()>::default()).is_err());
    let core = s3lite_s3client::NewCore("example.com", Options::<()>::default()).unwrap();
    assert_eq!(core.EndpointURL().Host, "example.com", "Core derefs to the client");
}

#[tokio::test]
async fn user_agent_carries_app_info_only_when_complete() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    c.BucketExists(&(), "bucket").await.unwrap();
    let ua = fake.last().header("user-agent").unwrap().to_string();
    assert!(ua.starts_with("s3.lite (") && ua.ends_with("s3client/v7.0.0"), "{}", ua);
    c.SetAppInfo("", "1.0");
    c.SetAppInfo("app", "");
    c.BucketExists(&(), "bucket").await.unwrap();
    assert_eq!(fake.last().header("user-agent").unwrap(), ua);
    c.SetAppInfo("app", "1.0");
    c.BucketExists(&(), "bucket").await.unwrap();
    assert!(fake.last().header("user-agent").unwrap().ends_with("s3client/v7.0.0 app/1.0"));
}

#[tokio::test]
async fn bucket_location_is_looked_up_once_and_cached() {
    let fake = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">eu-central-1</LocationConstraint>") } else { Resp::ok() }).await;
    let c = client_with(&fake, |o| o.Region = String::new());
    c.BucketExists(&(), "bucket").await.unwrap();
    c.BucketExists(&(), "bucket").await.unwrap();
    let reqs = fake.requests();
    assert_eq!(reqs.len(), 3, "one lookup, two HEAD requests: {:?}", reqs.iter().map(|r| &r.target).collect::<Vec<_>>());
    assert_eq!(reqs[0].q("location"), Some(""));
    for r in &reqs[1..] {
        assert!(r.header("authorization").unwrap().contains("/eu-central-1/s3/aws4_request"));
    }
    // EU is the legacy name of eu-west-1, an empty constraint means us-east-1
    let eu = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint>EU</LocationConstraint>") } else { Resp::ok() }).await;
    client_with(&eu, |o| o.Region = String::new()).BucketExists(&(), "bucket").await.unwrap();
    assert!(eu.last().header("authorization").unwrap().contains("/eu-west-1/"));
    let empty = Fake::start(|r| if r.has_query("location") { Resp::xml(200, "<LocationConstraint/>") } else { Resp::ok() }).await;
    client_with(&empty, |o| o.Region = String::new()).BucketExists(&(), "bucket").await.unwrap();
    assert!(empty.last().header("authorization").unwrap().contains("/us-east-1/"));
    // a lookup failure that is not NoSuchBucket falls back to us-east-1; NoSuchBucket is reported
    let denied = Fake::start(|r| if r.has_query("location") { Resp::error(403, "AccessDenied", "no") } else { Resp::ok() }).await;
    client_with(&denied, |o| o.Region = String::new()).BucketExists(&(), "bucket").await.unwrap();
    assert!(denied.last().header("authorization").unwrap().contains("/us-east-1/"));
    let missing = Fake::start(|_| Resp::error(404, "NoSuchBucket", "gone")).await;
    let ok = client_with(&missing, |o| o.Region = String::new()).BucketExists(&(), "bucket").await;
    assert_eq!(ok.unwrap(), false, "NoSuchBucket from the lookup reads as 'does not exist'");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_check_marks_the_client_offline_and_recovers() {
    // reserve a port nobody listens on
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let addr = format!("127.0.0.1:{port}");
    let c = s3lite_s3client::New(&addr, Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), MaxRetries: 1, ..Default::default() }).unwrap();
    assert!(c.IsOnline() && !c.IsOffline(), "unknown health counts as online");
    assert!(c.HealthCheck(Duration::from_millis(500)).is_err());
    let stop = c.HealthCheck(Duration::from_secs(1)).unwrap();
    assert!(c.IsOnline());
    let again = c.HealthCheck(Duration::from_secs(1)).unwrap();
    again(); // the second registration is a no-op
    assert!(c.BucketExists(&(), "bucket").await.is_err());
    assert!(c.IsOffline(), "a refused connection marks the client offline");
    // the endpoint comes back: the probe flips the client online again
    let _fake = Fake::start_on(&addr, |_| Resp::ok()).await;
    let mut online = false;
    for _ in 0..40 {
        if c.IsOnline() {
            online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(online, "client did not recover");
    stop();
    assert!(!c.IsOffline());
}
