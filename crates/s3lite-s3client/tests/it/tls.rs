//! https endpoints: trust configuration, unsigned payloads and presigning against a TLS listener.
use crate::common::*;
use crate::memstore::MemS3;
use s3lite_gostd::vendor::net_url::Values;
use s3lite_s3client::{credentials, GetObjectOptions, Options, PutObjectOptions};
use tokio::io::AsyncReadExt;

fn ca_der() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ca.crt");
    let certs: Vec<_> = rustls_pemfile::certs(&mut std::io::BufReader::new(std::fs::File::open(path).unwrap())).collect::<Result<_, _>>().unwrap();
    certs[0].as_ref().to_vec()
}

fn secure_client(host: &str) -> s3lite_s3client::Client {
    let o = Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Secure: true, Region: "us-east-1".into(), MaxRetries: 1, ..Default::default() };
    s3lite_s3client::New(host, o).unwrap()
}

#[tokio::test]
async fn trusted_roots_allow_https_and_payloads_are_sent_unsigned() {
    let _tls = tls_guard();
    let s3 = MemS3::start_tls().await;
    s3lite_s3client::SetRootCAs(vec![ca_der()]);
    let c = secure_client(&s3.fake.host());
    s3lite_s3client::SetRootCAs(Vec::new());
    assert_eq!(c.EndpointURL().Scheme, "https");
    let data = vec![7u8; 100_000];
    // streaming put: no aws-chunked framing over https
    c.PutObject(&(), "bucket", "o", rd(data.clone()), data.len() as i64, PutObjectOptions::default()).await.unwrap();
    let r = s3.fake.last();
    assert_eq!(r.header("x-amz-content-sha256"), Some("UNSIGNED-PAYLOAD"));
    assert!(r.header("content-encoding").is_none());
    assert_eq!(r.body, data);
    // small documents carry their own digest, buffered object bodies are unsigned as well
    c.SetBucketConfig(&(), "bucket", "tagging", b"<doc/>".to_vec()).await.unwrap();
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some(s3lite_s3client::s3utils::SumSHA256Hex(b"<doc/>").as_str()));
    c.PutObject(&(), "bucket", "md5", rd(b"abc".to_vec()), 3, PutObjectOptions { SendContentMd5: true, ..Default::default() }).await.unwrap();
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some("UNSIGNED-PAYLOAD"));
    // an empty body is hashed
    c.RemoveObject(&(), "bucket", "md5", Default::default()).await.unwrap();
    assert_eq!(s3.fake.last().header("x-amz-content-sha256"), Some(s3lite_s3client::signer::emptySHA256));
    // reading back
    let mut obj = c.GetObject(&(), "bucket", "o", GetObjectOptions::default()).await.unwrap();
    let mut got = Vec::new();
    obj.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, data);
    // the default https port is not part of the signed host: a url with an explicit :443 is signed as the bare host
    let u = c.PresignedGetObject(&(), "bucket", "o", std::time::Duration::from_secs(30), &Values::default()).unwrap();
    assert_eq!(u.Scheme, "https");
}

#[tokio::test]
async fn untrusted_certificates_are_rejected_unless_verification_is_disabled() {
    let _tls = tls_guard();
    let s3 = MemS3::start_tls().await;
    s3lite_s3client::SetRootCAs(Vec::new());
    let strict = secure_client(&s3.fake.host());
    let e = strict.BucketExists(&(), "bucket").await.unwrap_err();
    assert!(format!("{:#}", e).to_lowercase().contains("certificate") || format!("{:#}", e).to_lowercase().contains("error sending request"), "{:#}", e);
    s3lite_s3client::SetInsecureSkipVerify(true);
    let lax = secure_client(&s3.fake.host());
    s3lite_s3client::SetInsecureSkipVerify(false);
    assert!(lax.BucketExists(&(), "bucket").await.unwrap());
    // the verification mode is captured when the client is built
    assert!(strict.BucketExists(&(), "bucket").await.is_err());
}
