//! s3.lite extensions of the client: PutObjectsSnowball (tar upload with auto extract) and
//! PutObjectFanOut (post-policy multipart form, `x-minio-fanout-list`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::base::*;
use base64::Engine as _;
use chrono::{DateTime, Utc};
use once_cell::sync::Lazy;
use std::any::Any;
use std::pin::Pin;
use tokio::sync::mpsc;

use super::client::Client;
use super::request::*;
use super::signer;
use super::types::*;

/// Resolver turning a `SnowballObject.Content` value (Go: io.Reader) of a type unknown to this
/// crate into a reader. The server registers one for its own object reader type.
pub type SnowballContentResolver = fn(&(dyn Any + Send)) -> Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>>;

static RESOLVER: Lazy<parking_lot::RwLock<Option<SnowballContentResolver>>> = Lazy::new(|| parking_lot::RwLock::new(None));

/// SetSnowballContentResolver registers a resolver for custom `SnowballObject.Content` types.
pub fn SetSnowballContentResolver(f: SnowballContentResolver) {
    *RESOLVER.write() = Some(f);
}

pub(crate) fn contentReader(content: &(dyn Any + Send)) -> Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
    if let Some(v) = content.downcast_ref::<Vec<u8>>() {
        return Some(Box::new(std::io::Cursor::new(v.clone())));
    }
    if let Some(v) = content.downcast_ref::<Bytes>() {
        return Some(Box::new(std::io::Cursor::new(v.clone())));
    }
    if let Some(v) = content.downcast_ref::<String>() {
        return Some(Box::new(std::io::Cursor::new(v.clone().into_bytes())));
    }
    if let Some(v) = content.downcast_ref::<std::io::Cursor<Vec<u8>>>() {
        return Some(Box::new(std::io::Cursor::new(v.get_ref().clone())));
    }
    if let Some(r) = *RESOLVER.read() {
        return r(content);
    }
    None
}

// ---------------------------------------------------------------------------------------------
// tar (ustar + PAX) writer

pub(crate) fn octal(buf: &mut [u8], v: u64) {
    let s = format!("{:0width$o}", v, width = buf.len() - 1);
    let b = s.as_bytes();
    let n = buf.len();
    let start = b.len().saturating_sub(n - 1);
    buf[..n - 1].copy_from_slice(&b[start..]);
    buf[n - 1] = 0;
}

pub(crate) fn tarHeader(name: &str, size: u64, mtime: i64, typeflag: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    let nb = name.as_bytes();
    let n = std::cmp::min(nb.len(), 100);
    h[..n].copy_from_slice(&nb[..n]);
    octal(&mut h[100..108], 0o644);
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    if size >= 1 << 33 {
        // too big for the field, the PAX record carries it
        octal(&mut h[124..136], 0);
    } else {
        octal(&mut h[124..136], size);
    }
    octal(&mut h[136..148], mtime.max(0) as u64);
    h[148..156].copy_from_slice(b"        ");
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    let cs = format!("{:06o}\0 ", sum);
    h[148..156].copy_from_slice(cs.as_bytes());
    h
}

pub(crate) fn paxRecord(key: &str, value: &str) -> Vec<u8> {
    let base = key.len() + value.len() + 3; // ' ' + '=' + '\n'
    let mut len = base + 1;
    loop {
        let digits = len.to_string().len();
        if base + digits == len {
            break;
        }
        len = base + digits;
        // converge
        if base + len.to_string().len() == len {
            break;
        }
    }
    format!("{} {}={}\n", len, key, value).into_bytes()
}

pub(crate) fn pad512(out: &mut Vec<u8>, n: usize) {
    let rem = n % 512;
    if rem != 0 {
        out.extend(std::iter::repeat(0u8).take(512 - rem));
    }
}

/// The PAX records an entry needs: the caller's, the full path of long names and the size of entries that do not
/// fit the 11 octal digits of the ustar header (8 GiB and more).
pub(crate) fn paxRecordsFor(name: &str, size: u64, records: &[(String, String)]) -> Vec<(String, String)> {
    let mut recs: Vec<(String, String)> = records.to_vec();
    if name.len() > 100 {
        recs.push(("path".to_string(), name.to_string()));
    }
    if size >= 1 << 33 {
        recs.push(("size".to_string(), size.to_string()));
    }
    recs
}

/// Appends one regular file entry (with PAX records) to the archive.
pub(crate) fn tarAppend(out: &mut Vec<u8>, name: &str, data: &[u8], mtime: i64, records: &[(String, String)]) {
    let recs = paxRecordsFor(name, data.len() as u64, records);
    if !recs.is_empty() {
        let mut pax = Vec::new();
        for (k, v) in recs.iter() {
            pax.extend(paxRecord(k, v));
        }
        let short: String = name.chars().take(60).collect();
        out.extend_from_slice(&tarHeader(&format!("PaxHeaders.0/{}", short), pax.len() as u64, mtime, b'x'));
        out.extend_from_slice(&pax);
        pad512(out, pax.len());
    }
    out.extend_from_slice(&tarHeader(name, data.len() as u64, mtime, b'0'));
    out.extend_from_slice(data);
    pad512(out, data.len());
}

// ---------------------------------------------------------------------------------------------

pub(super) async fn putObjectsSnowball(client: &Client, bucketName: &str, opts: SnowballOptions, mut objs: mpsc::Receiver<SnowballObject>) -> Result<()> {
    checkBucket(bucketName)?;
    let mut popts = opts.Opts.clone();
    popts.UserMetadata.insert("Snowball-Auto-Extract".to_string(), "true".to_string());
    popts.DisableMultipart = true;
    let mut tar: Vec<u8> = Vec::new();
    let mut count = 0;
    // Go's archive/tar writer keeps the bytes an entry did not receive as a pending error: with SkipErrs the entry
    // is only "skipped" in the loop, but the next WriteHeader (or the final Flush) fails with
    // `archive/tar: missed writing N bytes` and the whole archive upload fails (the caller falls back to
    // uploading the objects one by one). `missed` is that pending state.
    let mut missed: i64 = 0;
    while let Some(mut obj) = objs.recv().await {
        if missed > 0 {
            if let Some(mut f) = obj.Close.take() {
                f();
            }
            return Err(anyhow!("archive/tar: missed writing {} bytes", missed));
        }
        let key = obj.Key.clone();
        let size = obj.Size;
        let versionID = obj.VersionID.clone();
        let modTime = obj.ModTime;
        let headers = obj.Headers.clone();
        let reader = contentReader(&*obj.Content);
        let closeFn = obj.Close.take();
        drop(obj);
        let res: Result<()> = async {
            let mut reader = match reader {
                Some(r) => r,
                None => return Err(errInvalidArgument("unsupported snowball object content type (register SetSnowballContentResolver)")),
            };
            let mut data = vec![0u8; std::cmp::max(size, 0) as usize];
            let mut got = 0usize;
            while got < data.len() {
                let n = match readSome(&mut *reader, &mut data[got..]).await {
                    Ok(n) => n,
                    Err(e) => {
                        missed = size - got as i64;
                        return Err(e);
                    }
                };
                if n == 0 {
                    break;
                }
                got += n;
            }
            data.truncate(got);
            if data.len() as i64 != size {
                missed = size - data.len() as i64;
                // Go: io.ErrUnexpectedEOF
                return Err(anyhow!("unexpected EOF"));
            }
            let mut records: Vec<(String, String)> = Vec::new();
            if versionID != "" {
                records.push(("minio.versionId".to_string(), versionID.clone()));
            }
            let mut keys: Vec<&String> = headers.keys().collect();
            keys.sort();
            for k in keys {
                records.push((format!("minio.metadata.{}", k), headers[k].join(",")));
            }
            let mtime = if modTime.is_go_zero() { Timestamp::now().timestamp() } else { modTime.timestamp() };
            tarAppend(&mut tar, &key, &data, mtime, &records);
            Ok(())
        }
        .await;
        if let Some(mut f) = closeFn {
            f();
        }
        match res {
            Ok(()) => count += 1,
            Err(e) => {
                if !opts.SkipErrs {
                    return Err(e);
                }
            }
        }
    }
    if missed > 0 {
        return Err(anyhow!("archive/tar: missed writing {} bytes", missed));
    }
    if count == 0 {
        return Ok(());
    }
    // archive trailer: two zero blocks
    tar.extend(std::iter::repeat(0u8).take(1024));
    let name = format!("snowball-{}.tar", uuid::Uuid::new_v4().simple());
    let size = tar.len() as i64;
    // the one reader type of the upload pipeline: the generic put code is instantiated once
    let body: Box<dyn tokio::io::AsyncRead + Send + Unpin> = Box::new(std::io::Cursor::new(tar));
    client.PutObject(&(), bucketName, &name, body, size, popts).await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// fan-out

pub(super) async fn putObjectFanOut<R: tokio::io::AsyncRead + Unpin + Send>(client: &Client, bucketName: &str, mut data: R, entries: Vec<PutObjectFanOutEntry>) -> Result<Vec<PutObjectFanOutResponse>> {
    checkBucket(bucketName)?;
    if entries.is_empty() {
        return Err(errInvalidArgument("fan out requests should not be empty"));
    }
    let c = &*client.inner;
    let creds = c.opts.Creds.Get()?;
    if creds.AccessKeyID == "" || creds.SecretAccessKey == "" {
        return Err(errInvalidArgument("Presigned operations are not supported for anonymous credentials"));
    }
    let region = c.bucketRegion(bucketName).await?;
    let now = Timestamp::now();
    let key = format!("{:x}", now.timestamp_nanos_opt().unwrap_or(0));
    let expiration = (now + chrono::Duration::minutes(15)).format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    let credential = format!("{}/{}", creds.AccessKeyID, signer::getScope(&region, &now, "s3"));
    let amzDate = now.format(signer::iso8601DateFormat).to_string();
    let mut conditions = vec![
        serde_json::json!(["eq", "$bucket", bucketName]),
        serde_json::json!(["eq", "$key", key]),
        serde_json::json!(["eq", "$x-amz-date", amzDate]),
        serde_json::json!(["eq", "$x-amz-algorithm", signer::signV4Algorithm]),
        serde_json::json!(["eq", "$x-amz-credential", credential]),
    ];
    if creds.SessionToken != "" {
        conditions.push(serde_json::json!(["eq", "$x-amz-security-token", creds.SessionToken]));
    }
    let policy = serde_json::json!({ "expiration": expiration, "conditions": conditions });
    let policyB64 = base64::engine::general_purpose::STANDARD.encode(policy.to_string());
    let signingKey = signer::getSigningKey(&creds.SecretAccessKey, &region, &now, "s3");
    let signature = hex::encode(signer::sumHMAC(&signingKey, policyB64.as_bytes()));

    let mut list = String::new();
    for e in entries.iter() {
        if e.Key == "" {
            return Err(errInvalidArgument("key cannot be empty in fan out request"));
        }
        list.push_str(&serde_json::to_string(e)?);
        list.push('\n');
    }
    let mut fileData = Vec::new();
    super::client::readToEnd(&mut data, &mut fileData).await?;

    let boundary = format!("{}", uuid::Uuid::new_v4().simple());
    let mut body: Vec<u8> = Vec::new();
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(format!("--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n", boundary, name, value).as_bytes());
    };
    field("bucket", bucketName);
    field("key", &key);
    field("x-amz-date", &amzDate);
    field("x-amz-algorithm", signer::signV4Algorithm);
    field("x-amz-credential", &credential);
    if creds.SessionToken != "" {
        field("x-amz-security-token", &creds.SessionToken);
    }
    field("policy", &policyB64);
    field("x-amz-signature", &signature);
    field("x-minio-fanout-list", &list);
    body.extend_from_slice(format!("--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"fanout-content\"\r\nContent-Type: application/octet-stream\r\n\r\n", boundary).as_bytes());
    body.extend_from_slice(&fileData);
    body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

    let (host, path) = c.target(bucketName, "");
    let url = c.makeURL(&host, &path, &[]);
    let headers = vec![("Content-Type".to_string(), format!("multipart/form-data; boundary={}", boundary)), ("User-Agent".to_string(), c.userAgent())];
    let resp = c.send("POST", &url, &headers, Bytes::from(body)).await?;
    let status = resp.status().as_u16();
    let h = resp.headers().clone();
    let rbody = resp.bytes().await.map_err(anyhow::Error::new)?;
    if status != 200 {
        return Err(anyhow::Error::new(c.respToError(status, &h, &rbody, bucketName, "")));
    }
    let mut out = Vec::with_capacity(entries.len());
    for m in serde_json::Deserializer::from_slice(&rbody).into_iter::<PutObjectFanOutResponse>() {
        out.push(m?);
    }
    Ok(out)
}
