//! vendor shim `azblob` (owner: G4) -- stand-in for github.com/Azure/azure-sdk-for-go/sdk/storage/azblob.
//! Blob REST client over Shared Key authentication (Put Blob / Put Block List, Get Blob, Delete Blob, List Blobs).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use std::collections::HashMap;
pub mod azcore;
pub mod azidentity;
use tokio::io::AsyncRead;

/// Stand-in for `azblob/blob` (alias of the SDK's blob package).
pub mod blob {
    use crate::prelude::*;

    /// AccessTier defines values for blob access tiers.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
    pub struct AccessTier(pub String);

    impl std::fmt::Display for AccessTier {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    pub const AccessTierArchive: &str = "Archive";
    pub const AccessTierCold: &str = "Cold";
    pub const AccessTierCool: &str = "Cool";
    pub const AccessTierHot: &str = "Hot";
    pub const AccessTierP10: &str = "P10";
    pub const AccessTierP15: &str = "P15";
    pub const AccessTierP20: &str = "P20";
    pub const AccessTierP30: &str = "P30";
    pub const AccessTierP4: &str = "P4";
    pub const AccessTierP40: &str = "P40";
    pub const AccessTierP50: &str = "P50";
    pub const AccessTierP6: &str = "P6";
    pub const AccessTierP60: &str = "P60";
    pub const AccessTierP70: &str = "P70";
    pub const AccessTierP80: &str = "P80";
    pub const AccessTierPremium: &str = "Premium";

    /// PossibleAccessTierValues returns the possible values for the AccessTier const type.
    pub fn PossibleAccessTierValues() -> Vec<AccessTier> {
        [
            AccessTierArchive,
            AccessTierCold,
            AccessTierCool,
            AccessTierHot,
            AccessTierP10,
            AccessTierP15,
            AccessTierP20,
            AccessTierP30,
            AccessTierP4,
            AccessTierP40,
            AccessTierP50,
            AccessTierP6,
            AccessTierP60,
            AccessTierP70,
            AccessTierP80,
            AccessTierPremium,
        ]
        .iter()
        .map(|s| AccessTier(s.to_string()))
        .collect()
    }

    /// HTTPRange defines a range of bytes within an HTTP resource, starting at offset and
    /// ending at offset+count. A zero-value HTTPRange indicates the entire resource. An HTTPRange
    /// which has an offset but no zero value count indicates from the offset to the resource's end.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct HTTPRange {
        pub Offset: i64,
        pub Count: i64,
    }
}

/// ClientOptions contains the optional parameters when creating a Client.
#[derive(Debug, Clone, Default)]
pub struct ClientOptions {}

/// SharedKeyCredential contains an account's name and its primary or secondary key.
#[derive(Debug, Clone, Default)]
pub struct SharedKeyCredential {
    pub accountName: String,
    pub accountKey: String,
}

/// NewSharedKeyCredential creates an immutable SharedKeyCredential containing the
/// storage account's name and either its primary or secondary key.
pub fn NewSharedKeyCredential(accountName: &str, accountKey: &str) -> Result<SharedKeyCredential> {
    // validate the key is base64 (the Go SDK decodes it up front)
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(accountKey.as_bytes())
        .map_err(|e| anyhow!("decode account key: {}", e))?;
    Ok(SharedKeyCredential { accountName: accountName.to_string(), accountKey: accountKey.to_string() })
}

/// Client represents a URL to Azure Blob Storage service allowing you to manipulate blob containers and blobs.
///
/// Requests are authenticated with the account's Shared Key (`NewClientWithSharedKeyCredential`);
/// token credentials (`NewClient`, Azure AD) are not supported and fail at request time.
#[derive(Debug, Clone, Default)]
pub struct Client {
    pub endpoint: String,
    pub sharedKey: Option<SharedKeyCredential>,
}

/// NewClient creates a Client object using the specified URL and a token credential (e.g. azidentity).
/// Token (Azure AD) authentication is not implemented: requests made by such a client return an error.
pub fn NewClient<C>(serviceURL: &str, cred: C, options: ClientOptions) -> Result<Client> {
    Ok(Client { endpoint: serviceURL.to_string(), sharedKey: None })
}

/// NewClientWithSharedKeyCredential creates a Client object using the specified URL and shared key credential.
pub fn NewClientWithSharedKeyCredential(serviceURL: &str, cred: SharedKeyCredential, options: ClientOptions) -> Result<Client> {
    Ok(Client { endpoint: serviceURL.to_string(), sharedKey: Some(cred) })
}

#[derive(Debug, Clone, Default)]
pub struct UploadStreamOptions {
    /// Concurrency indicates the maximum number of blocks to upload in parallel (0=default)
    pub Concurrency: i32,
    pub AccessTier: Option<blob::AccessTier>,
    /// Metadata is a map of name-value pairs.
    pub Metadata: HashMap<String, Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct UploadStreamResponse {
    pub ETag: Option<String>,
    pub VersionID: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadStreamOptions {
    pub Range: blob::HTTPRange,
}

pub struct DownloadStreamResponse {
    /// Body is the (streaming) response body.
    pub Body: Box<dyn AsyncRead + Unpin + Send>,
}

#[derive(Debug, Clone, Default)]
pub struct DeleteBlobOptions {}

#[derive(Debug, Clone, Default)]
pub struct DeleteBlobResponse {}

#[derive(Debug, Clone, Default)]
pub struct ListBlobsFlatOptions {
    pub Prefix: Option<String>,
    pub MaxResults: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct BlobItem {
    pub Name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ListBlobsFlatSegment {
    pub BlobItems: Vec<BlobItem>,
}

#[derive(Debug, Clone, Default)]
pub struct ListBlobsFlatResponse {
    pub Segment: ListBlobsFlatSegment,
}

/// ListBlobsFlatPager is the Go `runtime.Pager[ListBlobsFlatResponse]`.
#[derive(Debug, Clone, Default)]
pub struct ListBlobsFlatPager {
    pub container: String,
    pub options: ListBlobsFlatOptions,
    pub endpoint: String,
    pub done: bool,
    pub marker: String,
    pub client: Client,
}

impl ListBlobsFlatPager {
    /// More returns true if there are more pages to retrieve.
    pub fn More(&self) -> bool {
        !self.done
    }

    /// NextPage advances the pager to the next page.
    pub async fn NextPage(&mut self) -> Result<ListBlobsFlatResponse> {
        if self.done {
            return Err(anyhow!("runtime.Pager: no more pages"));
        }
        let mut q: Vec<(String, String)> = vec![("restype".into(), "container".into()), ("comp".into(), "list".into())];
        if let Some(p) = &self.options.Prefix {
            if p != "" {
                q.push(("prefix".into(), p.clone()));
            }
        }
        if let Some(m) = self.options.MaxResults {
            if m > 0 {
                q.push(("maxresults".into(), m.to_string()));
            }
        }
        if self.marker != "" {
            q.push(("marker".into(), self.marker.clone()));
        }
        let resp = self.client.call("GET", &format!("/{}", self.container), q, Vec::new(), Bytes::new()).await?;
        let body = resp.text().await?;
        let mut seg = ListBlobsFlatSegment::default();
        let blobRe = regex::Regex::new(r"(?s)<Blob>\s*<Name>(.*?)</Name>").unwrap();
        for c in blobRe.captures_iter(&body) {
            let name = quick_xml::escape::unescape(&c[1]).map(|s| s.to_string()).unwrap_or_else(|_| c[1].to_string());
            seg.BlobItems.push(BlobItem { Name: Some(name) });
        }
        let next = regex::Regex::new(r"<NextMarker>(.*?)</NextMarker>").unwrap().captures(&body).map(|c| c[1].to_string()).unwrap_or_default();
        self.marker = next.clone();
        if next == "" {
            self.done = true;
        }
        Ok(ListBlobsFlatResponse { Segment: seg })
    }
}

const apiVersion: &str = "2021-08-06";
/// Size of a block of a block blob upload.
const blockSize: usize = 4 * 1024 * 1024;

fn encodeBlobPath(p: &str) -> String {
    let mut out = String::new();
    for &b in p.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

impl Client {
    /// Sends a Shared Key signed request. `path` is the unencoded `/container[/blob]` path.
    async fn call(&self, method: &str, path: &str, query: Vec<(String, String)>, mut headers: Vec<(String, String)>, body: Bytes) -> Result<reqwest::Response> {
        use hmac::{Hmac, Mac};
        let key = self.sharedKey.as_ref().ok_or_else(|| anyhow!("azblob: only Shared Key authentication is supported by this client"))?;
        let base = url::Url::parse(&self.endpoint).map_err(|e| anyhow!("azblob: invalid endpoint {:?}: {}", self.endpoint, e))?;
        let basePath = base.path().trim_end_matches('/').to_string();
        let urlPath = format!("{}{}", basePath, encodeBlobPath(path));

        let now = Timestamp::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        headers.push(("x-ms-date".into(), now));
        headers.push(("x-ms-version".into(), apiVersion.into()));

        // canonicalized headers
        let mut ms: Vec<(String, String)> = headers.iter().filter(|(k, _)| k.to_lowercase().starts_with("x-ms-")).map(|(k, v)| (k.to_lowercase(), v.trim().to_string())).collect();
        ms.sort();
        let canonHeaders: String = ms.iter().map(|(k, v)| format!("{}:{}\n", k, v)).collect();
        // canonicalized resource
        let decodedPath = percent_encoding::percent_decode_str(&urlPath).decode_utf8_lossy().to_string();
        let mut canonRes = format!("/{}{}", key.accountName, decodedPath);
        let mut qs: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
        for (k, v) in query.iter() {
            qs.entry(k.to_lowercase()).or_default().push(v.clone());
        }
        for (k, mut vs) in qs {
            vs.sort();
            canonRes.push_str(&format!("\n{}:{}", k, vs.join(",")));
        }
        let hv = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).unwrap_or_default();
        let contentLength = if body.is_empty() { String::new() } else { body.len().to_string() };
        let stringToSign = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n\n{}\n{}\n{}\n{}\n{}\n{}{}",
            method,
            hv("Content-Encoding"),
            hv("Content-Language"),
            contentLength,
            hv("Content-MD5"),
            hv("Content-Type"),
            hv("If-Modified-Since"),
            hv("If-Match"),
            hv("If-None-Match"),
            hv("If-Unmodified-Since"),
            hv("Range"),
            canonHeaders,
            canonRes
        );
        let rawKey = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.decode(key.accountKey.as_bytes()).map_err(|e| anyhow!("decode account key: {}", e))?
        };
        let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(&rawKey).map_err(|e| anyhow!("{}", e))?;
        mac.update(stringToSign.as_bytes());
        let sig = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
        };
        headers.push(("Authorization".into(), format!("SharedKey {}:{}", key.accountName, sig)));

        let mut full = format!("{}://{}{}", base.scheme(), base.host_str().unwrap_or(""), "");
        if let Some(p) = base.port() {
            full.push_str(&format!(":{}", p));
        }
        full.push_str(&urlPath);
        if !query.is_empty() {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in query.iter() {
                ser.append_pair(k, v);
            }
            full.push('?');
            full.push_str(&ser.finish().replace('+', "%20"));
        }
        let client = azHTTP();
        let mut rb = client.request(reqwest::Method::from_bytes(method.as_bytes())?, &full);
        for (k, v) in headers.iter() {
            rb = rb.header(k.as_str(), v.as_str());
        }
        if !body.is_empty() || matches!(method, "PUT" | "POST") {
            rb = rb.body(body);
        }
        let resp = rb.send().await?;
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let code = resp.headers().get("x-ms-error-code").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let hdrs: HashMap<String, Vec<String>> = {
            let mut m: HashMap<String, Vec<String>> = HashMap::new();
            for (k, v) in resp.headers().iter() {
                m.entry(k.as_str().to_string()).or_default().push(v.to_str().unwrap_or("").to_string());
            }
            m
        };
        let rawBody = resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
        let mut errCode = code;
        if errCode == "" {
            if let Some(c) = regex::Regex::new(r"<Code>(.*?)</Code>").unwrap().captures(&String::from_utf8_lossy(&rawBody)) {
                errCode = c[1].to_string();
            }
        }
        Err(anyhow::Error::new(azcore::ResponseError {
            ErrorCode: errCode,
            StatusCode: status.as_u16() as i32,
            RawResponse: Some(azcore::RawResponse {
                Status: status.to_string(),
                StatusCode: status.as_u16() as i32,
                Header: hdrs,
                Body: rawBody,
                Method: method.to_string(),
                URL: full,
            }),
        }))
    }

    fn metaHeaders(o: &UploadStreamOptions) -> Vec<(String, String)> {
        let mut h = Vec::new();
        for (k, v) in o.Metadata.iter() {
            h.push((format!("x-ms-meta-{}", k), v.clone().unwrap_or_default()));
        }
        if let Some(t) = &o.AccessTier {
            if t.0 != "" {
                h.push(("x-ms-access-tier".into(), t.0.clone()));
            }
        }
        h
    }

    /// UploadStream copies the file held in io.Reader to the Blob at blobName in container.
    /// Data up to one block is uploaded with Put Blob, anything larger with Put Block / Put Block List.
    pub async fn UploadStream<R>(&self, containerName: &str, blobName: &str, body: R, o: UploadStreamOptions) -> Result<UploadStreamResponse>
    where
        R: AsyncRead + Unpin + Send,
    {
        use base64::Engine as _;
        use tokio::io::AsyncReadExt;
        let mut body = body;
        let path = format!("/{}/{}", containerName, blobName);
        async fn fill<R: AsyncRead + Unpin + Send>(r: &mut R) -> std::io::Result<(Vec<u8>, bool)> {
            let mut buf = vec![0u8; blockSize];
            let mut n = 0;
            while n < blockSize {
                let k = r.read(&mut buf[n..]).await?;
                if k == 0 {
                    buf.truncate(n);
                    return Ok((buf, true));
                }
                n += k;
            }
            Ok((buf, false))
        }
        let (first, eof) = fill(&mut body).await?;
        if eof {
            let mut h = Self::metaHeaders(&o);
            h.push(("x-ms-blob-type".into(), "BlockBlob".into()));
            let resp = self.call("PUT", &path, Vec::new(), h, Bytes::from(first)).await?;
            return Ok(UploadStreamResponse {
                ETag: resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(|s| s.to_string()),
                VersionID: resp.headers().get("x-ms-version-id").and_then(|v| v.to_str().ok()).map(|s| s.to_string()),
            });
        }
        let mut ids: Vec<String> = Vec::new();
        let mut block = first;
        loop {
            let id = base64::engine::general_purpose::STANDARD.encode(format!("{:06}", ids.len()));
            if block.is_empty() {
                break;
            }
            self.call("PUT", &path, vec![("comp".into(), "block".into()), ("blockid".into(), id.clone())], Vec::new(), Bytes::from(std::mem::take(&mut block))).await?;
            ids.push(id);
            let (next, eof) = fill(&mut body).await?;
            block = next;
            if eof {
                if !block.is_empty() {
                    let id = base64::engine::general_purpose::STANDARD.encode(format!("{:06}", ids.len()));
                    self.call("PUT", &path, vec![("comp".into(), "block".into()), ("blockid".into(), id.clone())], Vec::new(), Bytes::from(std::mem::take(&mut block))).await?;
                    ids.push(id);
                }
                break;
            }
        }
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><BlockList>");
        for id in ids.iter() {
            xml.push_str(&format!("<Latest>{}</Latest>", id));
        }
        xml.push_str("</BlockList>");
        let resp = self.call("PUT", &path, vec![("comp".into(), "blocklist".into())], Self::metaHeaders(&o), Bytes::from(xml.into_bytes())).await?;
        Ok(UploadStreamResponse {
            ETag: resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(|s| s.to_string()),
            VersionID: resp.headers().get("x-ms-version-id").and_then(|v| v.to_str().ok()).map(|s| s.to_string()),
        })
    }

    /// DownloadStream reads a range of bytes from a blob. The response also includes the blob's properties and metadata.
    pub async fn DownloadStream(&self, containerName: &str, blobName: &str, o: DownloadStreamOptions) -> Result<DownloadStreamResponse> {
        use futures::TryStreamExt;
        let mut h = Vec::new();
        let r = o.Range;
        if r.Count > 0 {
            h.push(("x-ms-range".to_string(), format!("bytes={}-{}", r.Offset, r.Offset + r.Count - 1)));
        } else if r.Offset > 0 {
            h.push(("x-ms-range".to_string(), format!("bytes={}-", r.Offset)));
        }
        let resp = self.call("GET", &format!("/{}/{}", containerName, blobName), Vec::new(), h, Bytes::new()).await?;
        let stream = resp.bytes_stream().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
        Ok(DownloadStreamResponse { Body: Box::new(tokio_util::io::StreamReader::new(stream)) })
    }

    /// DeleteBlob marks the specified blob or snapshot for deletion.
    pub async fn DeleteBlob(&self, containerName: &str, blobName: &str, o: DeleteBlobOptions) -> Result<DeleteBlobResponse> {
        self.call("DELETE", &format!("/{}/{}", containerName, blobName), Vec::new(), Vec::new(), Bytes::new()).await?;
        Ok(DeleteBlobResponse {})
    }

    /// NewListBlobsFlatPager returns a pager for blobs starting from the specified Marker.
    pub fn NewListBlobsFlatPager(&self, containerName: &str, o: ListBlobsFlatOptions) -> ListBlobsFlatPager {
        ListBlobsFlatPager { container: containerName.to_string(), options: o, endpoint: self.endpoint.clone(), done: false, marker: String::new(), client: self.clone() }
    }
}

fn azHTTP() -> reqwest::Client {
    static C: once_cell::sync::Lazy<reqwest::Client> = once_cell::sync::Lazy::new(|| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().expect("azblob http client"));
    C.clone()
}
