//! The admin client against a scripted HTTP endpoint: request line, signature headers, bodies, error mapping.
use crate::fake::{Fake, Req, Resp};
use s3lite_madmin::client::{httpRespToErrorResponse, AliveOpts, ErrorResponse, NewAnonymousClient, NewAnonymousClientNoEndpoint, NewWithOptions, Options};
use s3lite_madmin::*;
use s3lite_s3client::credentials;
use std::collections::HashMap;
use std::sync::Arc;

const AK: &str = "AKIAIOSFODNN7EXAMPLE";
const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

async fn endpoint() -> Fake {
    Fake::start(|_| Resp::json("{}")).await
}

fn admin(f: &Fake) -> AdminClient {
    s3lite_madmin::client::New(&f.host(), AK, SK, false).expect("client")
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(b))
}

fn auth_ok(r: &Req, payload_sha: &str) {
    let a = r.header("authorization").expect("authorization");
    assert!(a.starts_with(&format!("AWS4-HMAC-SHA256 Credential={}/", AK)), "{}", a);
    assert!(a.contains("/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date"), "{}", a);
    assert!(a.contains(", Signature="), "{}", a);
    assert_eq!(r.header("x-amz-content-sha256"), Some(payload_sha));
    assert_eq!(r.header("x-amz-date").map(str::len), Some(16));
    assert!(r.header("user-agent").unwrap().starts_with("s3.lite ("));
}

#[tokio::test]
async fn server_info_is_a_signed_get_of_the_info_path() {
    let f = Fake::start(|_| Resp::json(r#"{"mode":"online","region":"eu-1","buckets":{"count":3}}"#)).await;
    let info = admin(&f).ServerInfo().await.unwrap();
    assert_eq!((info.Mode.as_str(), info.Region.as_str(), info.Buckets.Count), ("online", "eu-1", 3));
    let r = f.last();
    assert_eq!((r.method.as_str(), r.path.as_str(), r.query.as_str()), ("GET", "/minio/admin/v3/info", ""));
    auth_ok(&r, EMPTY_SHA256);
    assert!(r.header("x-amz-security-token").is_none());
    assert!(r.header("authorization").unwrap().contains("/us-east-1/s3/aws4_request"));
}

#[tokio::test]
async fn server_info_maps_a_non_200_answer_to_an_error_response() {
    let body = "<Error><Code>AccessDenied</Code><Message>nope</Message><RequestId>R1</RequestId><HostId>H1</HostId></Error>";
    let f = Fake::start(move |_| Resp::status(403).body(body)).await;
    let err = admin(&f).ServerInfo().await.unwrap_err();
    let e = err.downcast_ref::<ErrorResponse>().expect("ErrorResponse");
    assert_eq!((e.Code.as_str(), e.Message.as_str(), e.RequestID.as_str(), e.HostID.as_str()), ("AccessDenied", "nope", "R1", "H1"));
    assert_eq!(err.to_string(), "nope");
}

#[tokio::test]
async fn server_info_rejects_a_malformed_body() {
    let f = Fake::start(|_| Resp::json("not json")).await;
    assert!(admin(&f).ServerInfo().await.is_err());
}

#[tokio::test]
async fn a_dropped_connection_is_a_transport_error() {
    let f = Fake::start(|_| Resp::hang_up()).await;
    let c = admin(&f);
    assert!(c.ServerInfo().await.is_err());
    assert!(c.ExecuteMethod(&(), "GET", RequestData::default()).await.is_err());
}

#[tokio::test]
async fn execute_method_sends_headers_query_and_body_and_returns_the_response() {
    let f = Fake::start(|_| Resp::status(207).body("answer")).await;
    let mut q = s3lite_gostd::vendor::net_url::Values::new();
    q.Add("b", "2 3");
    q.Add("a", "1");
    q.Add("flag", "");
    let req = RequestData {
        CustomHeaders: HashMap::from([("X-Extra".to_string(), vec!["v1".to_string(), "v2".to_string()])]),
        QueryValues: q,
        RelPath: "/v3/custom".into(),
        Content: b"payload".to_vec(),
    };
    let resp = admin(&f).ExecuteMethod(&(), "POST", req).await.unwrap();
    assert_eq!(resp.StatusCode, 207);
    assert_eq!(resp.Status, "207 Multi-Status");
    assert_eq!(resp.ContentLength, 6);
    let r = f.last();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/minio/admin/v3/custom"));
    assert_eq!(r.query, "a=1&b=2%203&flag=");
    assert_eq!(r.body, b"payload");
    assert_eq!(r.header("content-length"), Some("7"));
    assert!(r.header("x-extra").unwrap().contains("v1"));
    auth_ok(&r, &sha256_hex(b"payload"));
}

#[tokio::test]
async fn execute_method_rejects_an_invalid_method() {
    let f = endpoint().await;
    assert!(admin(&f).ExecuteMethod(&(), "BAD METHOD", RequestData::default()).await.is_err());
    assert!(f.requests().is_empty());
}

#[tokio::test]
async fn session_tokens_are_signed_and_sent() {
    let f = endpoint().await;
    let opts = Options { Creds: credentials::NewStaticV4(AK, SK, "TOKEN123"), Region: "eu-west-2".into(), ..Default::default() };
    NewWithOptions(&f.host(), opts).unwrap().ServerInfo().await.unwrap();
    let r = f.last();
    assert_eq!(r.header("x-amz-security-token"), Some("TOKEN123"));
    let a = r.header("authorization").unwrap();
    assert!(a.contains("/eu-west-2/s3/aws4_request") && a.contains("x-amz-security-token"), "{}", a);
}

#[tokio::test]
async fn app_info_extends_the_user_agent_only_when_complete() {
    let f = endpoint().await;
    let mut c = admin(&f);
    c.SetAppInfo("", "1.0");
    c.ServerInfo().await.unwrap();
    assert!(f.last().header("user-agent").unwrap().ends_with("madmin-go/3.0.0"));
    c.SetAppInfo("mc", "2.1");
    c.ServerInfo().await.unwrap();
    assert!(f.last().header("user-agent").unwrap().ends_with("madmin-go/3.0.0 mc/2.1"));
}

#[tokio::test]
async fn a_custom_transport_is_used() {
    let f = endpoint().await;
    let t = Arc::new(reqwest::Client::builder().build().unwrap());
    let opts = Options { Creds: credentials::NewStaticV4(AK, SK, ""), Transport: Some(t.clone()), ..Default::default() };
    let mut c = NewWithOptions(&f.host(), opts).unwrap();
    c.SetCustomTransport(t);
    c.ServerInfo().await.unwrap();
    assert_eq!(f.requests().len(), 1);
    assert_eq!(c.GetEndpointURL().Host, f.host());
}

#[test]
fn endpoints_are_validated() {
    use s3lite_madmin::client::New;
    assert!(New("", AK, SK, false).err().unwrap().to_string().contains("cannot be empty"));
    assert!(New("host:9000/prefix", AK, SK, false).err().unwrap().to_string().contains("paths are not allowed"));
    assert!(New("http://", AK, SK, false).is_err());
    assert!(New("file:///tmp/x", AK, SK, false).err().unwrap().to_string().contains("has no host"));
    assert_eq!(New("host:9000", AK, SK, true).unwrap().GetEndpointURL().Scheme, "https");
    assert_eq!(New("http://host:9000/", AK, SK, true).unwrap().GetEndpointURL().Scheme, "http");
}

struct Broken;

impl credentials::Provider for Broken {
    fn Retrieve(&self) -> anyhow::Result<credentials::Value> {
        Err(anyhow::anyhow!("no credentials"))
    }

    fn IsExpired(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn failing_credentials_stop_the_request() {
    let f = endpoint().await;
    let c = NewWithOptions(&f.host(), Options { Creds: credentials::New(Box::new(Broken)), ..Default::default() }).unwrap();
    assert!(c.ServerInfo().await.unwrap_err().to_string().contains("no credentials"));
    assert!(c.ExecuteMethod(&(), "GET", RequestData::default()).await.is_err());
    assert!(f.requests().is_empty());
}

#[test]
fn error_responses_are_parsed_from_json_xml_and_plain_bodies() {
    let j = httpRespToErrorResponse(400, "400 Bad Request", br#"{"Code":"X","Message":"m","RequestId":"r","HostId":"h","Region":"eu"}"#);
    assert_eq!((j.Code.as_str(), j.Message.as_str(), j.RequestID.as_str(), j.HostID.as_str(), j.Region.as_str()), ("X", "m", "r", "h", "eu"));
    let x = httpRespToErrorResponse(400, "s", b"<Error><Code>C</Code><Message>M</Message></Error>");
    assert_eq!((x.Code.as_str(), x.Message.as_str(), x.RequestID.as_str()), ("C", "M", ""));
    let unterminated = httpRespToErrorResponse(500, "500 Internal", b"<Code>C");
    assert_eq!((unterminated.Code.as_str(), unterminated.Message.as_str()), ("500 Internal", "<Code>C"));
    let plain = httpRespToErrorResponse(502, "502 Bad Gateway", b"oops");
    assert_eq!((plain.Code.as_str(), plain.Message.as_str()), ("502 Bad Gateway", "oops"));
    let empty = httpRespToErrorResponse(504, "504 Timeout", b"");
    assert_eq!(empty.Message, "504 Timeout");
    let blank_json = httpRespToErrorResponse(500, "500", b"{}");
    assert_eq!(blank_json.Code, "500");
    assert_eq!(plain.Error(), "oops");
    assert_eq!(ErrorResponse::default().to_string(), "");
}

#[tokio::test]
async fn site_replication_peer_calls_use_their_paths_and_bodies() {
    let f = endpoint().await;
    let c = admin(&f);
    c.SRPeerJoin(SRPeerJoinReq::default()).await.unwrap();
    c.SRPeerReplicateIAMItem(SRIAMItem::default()).await.unwrap();
    c.SRPeerReplicateBucketMeta(SRBucketMeta::default()).await.unwrap();
    c.SRPeerEdit(PeerInfo { Name: "p1".into(), ..Default::default() }).await.unwrap();
    c.SRStateEdit(SRStateEditReq::default()).await.unwrap();
    c.SRPeerRemove(SRRemoveReq { RequestingDepID: "dep".into(), ..Default::default() }).await.unwrap();
    let reqs = f.requests();
    let want = [
        "/minio/admin/v3/site-replication/peer/join",
        "/minio/admin/v3/site-replication/peer/iam-item",
        "/minio/admin/v3/site-replication/peer/bucket-meta",
        "/minio/admin/v3/site-replication/peer/edit",
        "/minio/admin/v3/site-replication/state/edit",
        "/minio/admin/v3/site-replication/peer/remove",
    ];
    assert_eq!(reqs.len(), want.len());
    for (g, w) in reqs.iter().zip(want) {
        assert_eq!((g.method.as_str(), g.path.as_str(), g.query.as_str()), ("PUT", w, "api-version=1"));
    }
    // the join body holds the service account secret: sealed with the caller's secret key (the peer handler opens it with that key)
    assert!(serde_json::from_slice::<SRPeerJoinReq>(&reqs[0].body).is_err(), "join body must not be plain JSON");
    let opened = s3lite_madmin::DecryptData(SK, &reqs[0].body[..]).expect("join body opens with the caller secret");
    assert!(serde_json::from_slice::<SRPeerJoinReq>(&opened).is_ok());
    assert_eq!(serde_json::from_slice::<PeerInfo>(&reqs[3].body).unwrap().Name, "p1");
    assert_eq!(serde_json::from_slice::<SRRemoveReq>(&reqs[5].body).unwrap().RequestingDepID, "dep");
    auth_ok(&reqs[0], &sha256_hex(&reqs[0].body));
}

#[tokio::test]
async fn bucket_ops_carry_the_operation_and_options_in_the_query() {
    let f = endpoint().await;
    let c = admin(&f);
    c.SRPeerBucketOps("b1", MakeWithVersioningBktOp, None).await.unwrap();
    let opts = HashMap::from([("lockEnabled".to_string(), "true".to_string())]);
    c.SRPeerBucketOps("b2", DeleteBucketBktOp, Some(&opts)).await.unwrap();
    let rs = f.requests();
    assert_eq!(rs[0].path, "/minio/admin/v3/site-replication/peer/bucket-ops");
    assert_eq!(rs[0].query, "api-version=1&bucket=b1&operation=make-with-versioning");
    assert_eq!(rs[1].query, "api-version=1&bucket=b2&lockEnabled=true&operation=delete-bucket");
}

#[tokio::test]
async fn peer_calls_surface_server_errors() {
    let f = Fake::start(|_| Resp::status(500).body("boom")).await;
    let c = admin(&f);
    let e = c.SRPeerJoin(SRPeerJoinReq::default()).await.unwrap_err();
    assert_eq!(e.downcast_ref::<ErrorResponse>().unwrap().Message, "boom");
    assert!(c.SRPeerBucketOps("b", DeleteBucketBktOp, None).await.is_err());
    assert!(c.SRPeerGetIDPSettings().await.is_err());
    assert!(c.SRMetaInfo(SRStatusOptions::default()).await.is_err());
}

#[tokio::test]
async fn idp_settings_and_meta_info_decode_their_answers() {
    let f = Fake::start(|r| {
        if r.path.ends_with("idp-settings") {
            Resp::json(r#"{"LDAP":{"IsLDAPEnabled":true},"OpenID":{"Enabled":false}}"#)
        } else {
            Resp::json(r#"{"Enabled":true,"Name":"site-a","DeploymentID":"d1"}"#)
        }
    })
    .await;
    let c = admin(&f);
    assert!(c.SRPeerGetIDPSettings().await.unwrap().LDAP.IsLDAPEnabled);
    let opts = SRStatusOptions { Buckets: true, Users: true, Entity: SRBucketEntity, EntityValue: "bk".into(), ..Default::default() };
    let info = c.SRMetaInfo(opts).await.unwrap();
    assert_eq!((info.Name.as_str(), info.DeploymentID.as_str()), ("site-a", "d1"));
    let want = "api-version=1&buckets=true&entity=bucket&entityvalue=bk&groups=false&ilm-expiry-rules=false&metrics=false&peer-state=false&policies=false&showDeleted=false&users=true";
    assert_eq!(f.last().query, want);
    let plain = c.SRMetaInfo(SRStatusOptions::default()).await.unwrap();
    assert!(!f.last().query.contains("entity="));
    assert!(plain.Enabled);
}

fn srv(endpoint: String, scheme: &str) -> ServerProperties {
    ServerProperties { Endpoint: endpoint, Scheme: scheme.into(), ..Default::default() }
}

#[tokio::test]
async fn anonymous_alive_reports_online_and_offline_servers() {
    let up = Fake::start(|r| if r.path == "/minio/health/ready" { Resp::ok() } else { Resp::status(503) }).await;
    let c = NewAnonymousClient(&up.host(), false).unwrap();
    let ctx = tokio_util::sync::CancellationToken::new();
    let mut rx = c.Alive(&ctx, AliveOpts { Readiness: true, Cluster: false }, vec![srv(up.host(), "")]);
    let h = rx.recv().await.unwrap();
    assert!(h.Online && h.Error.is_none());
    assert_eq!(h.Endpoint.path(), "/minio/health/ready");
    assert!(h.Latency.Curr > std::time::Duration::ZERO && h.Latency.Max >= h.Latency.Curr);
    assert!(rx.recv().await.is_none());
    let mut rx = c.Alive(&ctx, AliveOpts::default(), vec![srv(up.host(), "http")]);
    let h = rx.recv().await.unwrap();
    assert!(!h.Online && h.Error.is_none());
    assert_eq!(h.Endpoint.path(), "/minio/health/live");
}

#[tokio::test]
async fn anonymous_alive_reports_bad_endpoints_and_cancellation() {
    let c = NewAnonymousClientNoEndpoint().unwrap();
    let ctx = tokio_util::sync::CancellationToken::new();
    let mut rx = c.Alive(&ctx, AliveOpts::default(), vec![srv("bad host:1".into(), "")]);
    let h = rx.recv().await.unwrap();
    assert!(!h.Online && h.Error.is_some());
    assert_eq!(h.Endpoint.as_str(), "http://invalid/");
    let slow = Fake::start(|_| Resp::hang_up()).await;
    let mut rx = c.Alive(&ctx, AliveOpts::default(), vec![srv(slow.host(), "")]);
    assert!(rx.recv().await.unwrap().Error.is_some());
    ctx.cancel();
    let mut rx = c.Alive(&ctx, AliveOpts::default(), vec![srv(slow.host(), "")]);
    assert_eq!(rx.recv().await.unwrap().Error.unwrap().to_string(), "context canceled");
    assert!(c.Alive(&ctx, AliveOpts::default(), vec![]).recv().await.is_none());
}

#[tokio::test]
async fn anonymous_client_accepts_transports_and_app_info() {
    let f = endpoint().await;
    let mut c = NewAnonymousClient(&f.host(), false).unwrap();
    assert!(NewAnonymousClient("", false).is_err());
    c.SetAppInfo("app", "1");
    c.SetAppInfo("", "");
    let t = Arc::new(reqwest::Client::new());
    c.SetCustomTransport(t.clone());
    c.SetCustomTransport(Some(t));
    c.SetCustomTransport(None::<Arc<reqwest::Client>>);
    c.SetCustomTransport(42u8);
    let ctx = tokio_util::sync::CancellationToken::new();
    let mut rx = c.Alive(&ctx, AliveOpts::default(), vec![srv(f.host(), "")]);
    assert!(rx.recv().await.unwrap().Online);
}

#[tokio::test]
async fn query_keys_without_values_are_sent_as_flags() {
    let f = Fake::start(|_| Resp::ok()).await;
    let mut q = s3lite_gostd::vendor::net_url::Values::new();
    q.0.insert("flag".to_string(), Vec::new());
    q.Add("a", "1");
    let req = RequestData { QueryValues: q, RelPath: "/v3/x".into(), ..Default::default() };
    admin(&f).ExecuteMethod(&(), "GET", req).await.unwrap();
    assert_eq!(f.last().query, "a=1&flag=");
}
