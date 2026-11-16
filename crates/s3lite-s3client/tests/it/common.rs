//! Shared helpers of the client tests.
#![allow(dead_code)]
use crate::fake::{Fake, Resp};
use s3lite_s3client::{credentials, Client, Core, Options};

pub const AK: &str = "AKIAIOSFODNN7EXAMPLE";
pub const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

/// Client against the fake endpoint with a fixed region (no bucket location lookups) and a short retry budget.
pub fn client(fake: &Fake) -> Client {
    client_with(fake, |_| {})
}

pub fn client_with(fake: &Fake, tweak: impl FnOnce(&mut Options<()>)) -> Client {
    let mut o = Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), MaxRetries: 2, ..Default::default() };
    tweak(&mut o);
    s3lite_s3client::New(&fake.host(), o).expect("client")
}

/// A server that answers every request with the same canned response.
pub async fn constant(resp: Resp) -> Fake {
    Fake::start(move |_| resp.clone()).await
}

pub fn list_v2_xml(keys: &[&str], prefixes: &[&str], truncated: bool, next: &str) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><Prefix></Prefix><KeyCount>1</KeyCount><MaxKeys>1000</MaxKeys><EncodingType>url</EncodingType>");
    s.push_str(&format!("<IsTruncated>{}</IsTruncated>", truncated));
    if next != "" {
        s.push_str(&format!("<NextContinuationToken>{}</NextContinuationToken>", next));
    }
    for k in keys {
        s.push_str(&format!(
            "<Contents><Key>{}</Key><LastModified>2024-01-02T03:04:05.000Z</LastModified><ETag>&quot;etag-{}&quot;</ETag><Size>{}</Size><StorageClass>STANDARD</StorageClass><Owner><ID>oid</ID><DisplayName>owner</DisplayName></Owner></Contents>",
            k,
            k,
            k.len()
        ));
    }
    for p in prefixes {
        s.push_str(&format!("<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>", p));
    }
    s.push_str("</ListBucketResult>");
    s
}

/// Low level client (copy, multipart primitives, raw listings) against the fake endpoint.
pub fn core(fake: &Fake) -> Core {
    let o = Options::<()> { Creds: credentials::NewStaticV4(AK, SK, ""), Region: "us-east-1".into(), MaxRetries: 2, ..Default::default() };
    s3lite_s3client::NewCore(&fake.host(), o).expect("core")
}

/// Secure clients read the process wide root certificate list: tests that create them (or change the list)
/// serialise on this lock.
static TLS: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn tls_guard() -> std::sync::MutexGuard<'static, ()> {
    TLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every upload of the tests reads from this one reader type so that the generic upload code of the client is
/// instantiated once.
pub type Rd = Box<dyn tokio::io::AsyncRead + Send + Unpin>;

pub fn rd(data: Vec<u8>) -> Rd {
    Box::new(std::io::Cursor::new(data))
}

/// Erases the type of a custom reader (see [`Rd`]).
pub fn boxed(r: impl tokio::io::AsyncRead + Send + Unpin + 'static) -> Rd {
    Box::new(r)
}
