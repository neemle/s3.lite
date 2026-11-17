//! Client construction, presigning, user agent, health check and process wide knobs.
use crate::common::*;
use crate::fake::{Fake, Resp};
use s3lite_urlkit::Values;
use s3lite_s3client::{PresignParams, PresignTarget};
use s3lite_s3client::{credentials, BucketLookupDNS, BucketLookupPath, Client, Header, Options, TlsOptions, ToErrorResponse};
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

#[test]
fn default_transport_and_tls_knobs() {
    assert!(s3lite_s3client::DefaultTransport(false).is_ok());
    assert!(s3lite_s3client::DefaultTransport(true).is_ok());
    // the root list only matters for secure clients: a broken certificate is rejected when the client is built
    let broken = || TlsOptions { RootCAs: vec![vec![1, 2, 3]], ..Default::default() };
    assert!(s3lite_s3client::New("example.com", Options::<()> { TLS: broken(), ..Default::default() }).is_ok(), "plain http ignores the root list");
    let e = s3lite_s3client::New("example.com", Options::<()> { Secure: true, TLS: broken(), ..Default::default() }).unwrap_err();
    assert!(format!("{e:#}").contains("certificate"), "{e:#}");
    // the knobs belong to the client that was given them
    let lax = TlsOptions { InsecureSkipVerify: true, ..Default::default() };
    let c = s3lite_s3client::New("example.com", Options::<()> { Secure: true, TLS: lax, ..Default::default() }).unwrap();
    c.SetCustomTransport(());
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
async fn presigned_v4_urls_are_path_style_and_signed() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    let mut params = Values::default();
    params.Set("response-content-type", "text/plain");
    let u = c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "dir/my object.txt", expires: Duration::from_mins(1) }, &params).unwrap();
    assert_eq!(u.Scheme, "http");
    assert_eq!(u.Host, fake.host());
    assert_eq!(u.Path, "/bucket/dir/my%20object.txt");
    for part in ["X-Amz-Algorithm=AWS4-HMAC-SHA256", "X-Amz-Expires=60", "X-Amz-SignedHeaders=host", "X-Amz-Signature=", "response-content-type=text%2Fplain", "X-Amz-Credential=AKIAIOSFODNN7EXAMPLE"] {
        assert!(u.RawQuery.contains(part), "{} in {}", part, u.RawQuery);
    }
    assert!(u.to_std_url().as_str().starts_with("http://"));
    assert_eq!(u.to_net_url().Host, u.Host);
    let n: s3lite_urlkit::URL = (&u).into();
    assert_eq!(n.Path, u.Path);
    assert_eq!(format!("{u}"), u.String());
    let head = c.PresignedHeadObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(5) }, &Values::default()).unwrap();
    assert!(head.RawQuery.contains("X-Amz-Expires=5"));
    let put = c.PresignedPutObject(&(), "bucket", "o", Duration::from_secs(5)).unwrap();
    assert!(put.RawQuery.contains("X-Amz-Signature="));
    // extra headers are signed too
    let mut extra = Header::default();
    extra.Set("x-amz-meta-a", "b");
    let h = c.PresignHeader(&(), "PUT", PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(5) }, PresignParams { reqParams: &Values::default(), extraHeaders: &extra }).unwrap();
    assert!(h.RawQuery.contains("X-Amz-SignedHeaders=host%3Bx-amz-meta-a"), "{}", h.RawQuery);
    assert_eq!(fake.count(), 0, "presigning never touches the network");
}

#[tokio::test]
async fn presign_argument_validation() {
    let fake = constant(Resp::ok()).await;
    let c = client(&fake);
    let p = &Values::default();
    let e = c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_millis(500) }, p).unwrap_err();
    assert_eq!(ToErrorResponse(&e).Message, "Expires cannot be lesser than 1 second.");
    let e = c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(604801) }, p).unwrap_err();
    assert_eq!(ToErrorResponse(&e).Message, "Expires cannot be greater than 7 days.");
    assert!(c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(604800) }, p).is_ok());
    let e = c.PresignedGetObject(&(), PresignTarget { bucketName: "x", objectName: "o", expires: Duration::from_secs(5) }, p).unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InvalidBucketName");
    let e = c.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: &"k".repeat(1025), expires: Duration::from_secs(5) }, p).unwrap_err();
    assert_eq!((ToErrorResponse(&e).Code.as_str(), ToErrorResponse(&e).StatusCode), ("NoSuchKey", 404));
    // a bucket level presign has no object name
    assert!(c.Presign(&(), "GET", PresignTarget { bucketName: "bucket", objectName: "", expires: Duration::from_secs(5) }, p).is_ok());
}

#[tokio::test]
async fn presign_with_v2_and_anonymous_credentials() {
    let fake = constant(Resp::ok()).await;
    let v2 = client_with(&fake, |o| o.Creds = credentials::NewStaticV2(AK, SK, "tok"));
    let u = v2.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_mins(1) }, &Values::default()).unwrap();
    assert!(u.RawQuery.contains("AWSAccessKeyId=") && u.RawQuery.contains("Signature=") && u.RawQuery.contains("Expires="), "{}", u.RawQuery);
    assert!(u.RawQuery.contains("X-Amz-Security-Token=tok"), "{}", u.RawQuery);
    let anon = client_with(&fake, |o| o.Creds = credentials::NewStaticV4("", "", ""));
    let mut params = Values::default();
    params.Set("a", "b");
    let u = anon.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_mins(1) }, &params).unwrap();
    assert_eq!(u.RawQuery, "a=b");
}

#[tokio::test]
async fn bucket_lookup_selects_path_or_virtual_host_style() {
    let fake = constant(Resp::ok()).await;
    let dns = client_with(&fake, |o| o.BucketLookup = BucketLookupDNS);
    let u = dns.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(5) }, &Values::default()).unwrap();
    assert_eq!((u.Host.clone(), u.Path.as_str()), (format!("bucket.{}", fake.host()), "/o"));
    let path = client_with(&fake, |o| o.BucketLookup = BucketLookupPath);
    let u = path.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(5) }, &Values::default()).unwrap();
    assert_eq!((u.Host, u.Path.as_str()), (fake.host(), "/bucket/o"));
    // amazon endpoints are virtual host style in auto mode
    let amazon = s3lite_s3client::New("s3.eu-west-1.amazonaws.com", Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Secure: true, ..Default::default() }).unwrap();
    let u = amazon.PresignedGetObject(&(), PresignTarget { bucketName: "bucket", objectName: "o", expires: Duration::from_secs(5) }, &Values::default()).unwrap();
    assert_eq!(u.Host, "bucket.s3.eu-west-1.amazonaws.com");
    assert!(u.RawQuery.contains("eu-west-1%2Fs3%2Faws4_request"), "region from the host: {}", u.RawQuery);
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
