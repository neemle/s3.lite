//! https endpoints: trust configuration, unsigned payloads and presigning against a TLS listener.
use crate::common::*;
use crate::memstore::MemS3;
use s3lite_s3client::{credentials, Options, TlsOptions};

fn secure_client(host: &str, tls: TlsOptions) -> s3lite_s3client::Client {
    let o = Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Secure: true, Region: "us-east-1".into(), MaxRetries: 1, TLS: tls, ..Default::default() };
    s3lite_s3client::New(host, o).unwrap()
}

#[tokio::test]
async fn untrusted_certificates_are_rejected_unless_verification_is_disabled() {
    let s3 = MemS3::start_tls().await;
    let strict = secure_client(&s3.fake.host(), TlsOptions::default());
    let e = strict.BucketExists(&(), "bucket").await.unwrap_err();
    assert!(format!("{e:#}").to_lowercase().contains("certificate") || format!("{e:#}").to_lowercase().contains("error sending request"), "{e:#}");
    let lax = secure_client(&s3.fake.host(), TlsOptions { InsecureSkipVerify: true, ..Default::default() });
    assert!(lax.BucketExists(&(), "bucket").await.unwrap());
    // the verification mode is captured when the client is built
    assert!(strict.BucketExists(&(), "bucket").await.is_err());
}
