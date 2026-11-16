//! Azure Blob (Shared Key) and GCS (JSON API) clients against in-process mocks of the services.
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::Router;
use base64::Engine as _;
use s3lite_gostd::vendor::storage::option;
use s3lite_gostd::vendor::{azblob, storage};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Store = Arc<Mutex<HashMap<String, Vec<u8>>>>;

fn qparam(uri: &Uri, key: &str) -> Option<String> {
    uri.query().and_then(|q| url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == key).map(|(_, v)| v.to_string()))
}

async fn serve(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{}", addr)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

// ---------------------------------------------------------------------------------------------
// Azure

const AZ_KEY_RAW: &[u8] = b"0123456789abcdef0123456789abcdef";

#[derive(Clone, Default)]
struct AzState {
    blobs: Store,
    blocks: Store,
}

async fn azure_handler(State(st): State<AzState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    // Shared Key: recompute the signature with the independent implementation below.
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    if !auth.starts_with("SharedKey acct:") {
        return (StatusCode::FORBIDDEN, HeaderMap::new(), Vec::new());
    }
    let expected = azure_sign(&method, &uri, &headers, body.len());
    if auth != format!("SharedKey acct:{}", expected) {
        let mut h = HeaderMap::new();
        h.insert("x-ms-error-code", HeaderValue::from_static("AuthenticationFailed"));
        return (StatusCode::FORBIDDEN, h, Vec::new());
    }
    let path = percent_encoding::percent_decode_str(uri.path().trim_start_matches('/')).decode_utf8_lossy().to_string();
    let comp = qparam(&uri, "comp");
    let mut h = HeaderMap::new();
    match (method.as_str(), comp.as_deref()) {
        ("PUT", None) => {
            st.blobs.lock().unwrap().insert(path, body.to_vec());
            h.insert("etag", HeaderValue::from_static("\"0xETAG\""));
            h.insert("x-ms-version-id", HeaderValue::from_static("ver-1"));
            (StatusCode::CREATED, h, Vec::new())
        }
        ("PUT", Some("block")) => {
            st.blocks.lock().unwrap().insert(format!("{}#{}", path, qparam(&uri, "blockid").unwrap()), body.to_vec());
            (StatusCode::CREATED, h, Vec::new())
        }
        ("PUT", Some("blocklist")) => {
            let xml = String::from_utf8_lossy(&body).to_string();
            let mut all = Vec::new();
            for part in xml.split("<Latest>").skip(1) {
                let id = part.split("</Latest>").next().unwrap();
                all.extend(st.blocks.lock().unwrap().get(&format!("{}#{}", path, id)).cloned().expect("block"));
            }
            st.blobs.lock().unwrap().insert(path, all);
            h.insert("etag", HeaderValue::from_static("\"0xLIST\""));
            (StatusCode::CREATED, h, Vec::new())
        }
        ("GET", None) if qparam(&uri, "restype").as_deref() == Some("container") => (StatusCode::NOT_FOUND, h, Vec::new()),
        ("GET", Some("list")) => {
            let prefix = qparam(&uri, "prefix").unwrap_or_default();
            let container = path.clone();
            let mut names: Vec<String> = st.blobs.lock().unwrap().keys().filter_map(|k| k.strip_prefix(&format!("{}/", container)).map(|s| s.to_string())).filter(|n| n.starts_with(&prefix)).collect();
            names.sort();
            let max: usize = qparam(&uri, "maxresults").and_then(|v| v.parse().ok()).unwrap_or(100);
            let marker = qparam(&uri, "marker").unwrap_or_default();
            let names: Vec<String> = names.into_iter().filter(|n| *n >= marker).collect();
            let page: Vec<&String> = names.iter().take(max).collect();
            let next = names.get(max).cloned().unwrap_or_default();
            let mut xml = String::from("<?xml version=\"1.0\"?><EnumerationResults><Blobs>");
            for n in page {
                xml.push_str(&format!("<Blob><Name>{}</Name><Properties/></Blob>", n));
            }
            xml.push_str(&format!("</Blobs><NextMarker>{}</NextMarker></EnumerationResults>", next));
            (StatusCode::OK, h, xml.into_bytes())
        }
        ("GET", None) => match st.blobs.lock().unwrap().get(&path) {
            None => {
                h.insert("x-ms-error-code", HeaderValue::from_static("BlobNotFound"));
                (StatusCode::NOT_FOUND, h, Vec::new())
            }
            Some(b) => {
                if let Some(r) = headers.get("x-ms-range").and_then(|v| v.to_str().ok()) {
                    let r = r.trim_start_matches("bytes=");
                    let (s, e) = r.split_once('-').unwrap();
                    let s: usize = s.parse().unwrap();
                    let e: usize = if e.is_empty() { b.len() - 1 } else { e.parse().unwrap() };
                    return (StatusCode::PARTIAL_CONTENT, h, b[s..=e.min(b.len() - 1)].to_vec());
                }
                (StatusCode::OK, h, b.clone())
            }
        },
        ("DELETE", None) => {
            if st.blobs.lock().unwrap().remove(&path).is_none() {
                h.insert("x-ms-error-code", HeaderValue::from_static("BlobNotFound"));
                return (StatusCode::NOT_FOUND, h, Vec::new());
            }
            (StatusCode::ACCEPTED, h, Vec::new())
        }
        _ => (StatusCode::BAD_REQUEST, h, Vec::new()),
    }
}

/// Independent Shared Key implementation for the mock (account `acct`).
fn azure_sign(method: &Method, uri: &Uri, headers: &HeaderMap, bodyLen: usize) -> String {
    use hmac::{Hmac, Mac};
    let get = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut ms: Vec<(String, String)> = headers.iter().filter(|(k, _)| k.as_str().starts_with("x-ms-")).map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap().trim().to_string())).collect();
    ms.sort();
    let canonHeaders: String = ms.iter().map(|(k, v)| format!("{}:{}\n", k, v)).collect();
    let mut res = format!("/acct{}", percent_encoding::percent_decode_str(uri.path()).decode_utf8_lossy());
    let mut q: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    if let Some(qs) = uri.query() {
        for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
            q.entry(k.to_lowercase()).or_default().push(v.to_string());
        }
    }
    for (k, mut v) in q {
        v.sort();
        res.push_str(&format!("\n{}:{}", k, v.join(",")));
    }
    let cl = if bodyLen == 0 { String::new() } else { bodyLen.to_string() };
    let sts = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n\n{}\n{}\n{}\n{}\n{}\n{}{}",
        method.as_str(), get("content-encoding"), get("content-language"), cl, get("content-md5"), get("content-type"),
        get("if-modified-since"), get("if-match"), get("if-none-match"), get("if-unmodified-since"), get("range"), canonHeaders, res
    );
    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(AZ_KEY_RAW).unwrap();
    mac.update(sts.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn azure_blob_shared_key_client() {
    let st = AzState::default();
    let ep = serve(Router::new().fallback(azure_handler).layer(axum::extract::DefaultBodyLimit::disable()).with_state(st.clone())).await;
    let key = base64::engine::general_purpose::STANDARD.encode(AZ_KEY_RAW);
    let cred = azblob::NewSharedKeyCredential("acct", &key).unwrap();
    let c = azblob::NewClientWithSharedKeyCredential(&ep, cred, azblob::ClientOptions::default()).unwrap();

    // small blob: Put Blob; large: blocks + block list
    let small = data(1000);
    let r = c.UploadStream("cont", "dir/small obj.bin", std::io::Cursor::new(small.clone()), azblob::UploadStreamOptions { Metadata: [("k".to_string(), Some("v".to_string()))].into(), ..Default::default() }).await.expect("upload small");
    assert_eq!(r.VersionID.as_deref(), Some("ver-1"));
    let big = data(10 * 1024 * 1024 + 5);
    c.UploadStream("cont", "big.bin", std::io::Cursor::new(big.clone()), Default::default()).await.expect("upload big");
    assert_eq!(st.blobs.lock().unwrap().get("cont/big.bin").unwrap(), &big);

    let mut d = c.DownloadStream("cont", "dir/small obj.bin", Default::default()).await.expect("download");
    let mut got = Vec::new();
    d.Body.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, small);
    let mut d = c.DownloadStream("cont", "big.bin", azblob::DownloadStreamOptions { Range: azblob::blob::HTTPRange { Offset: 100, Count: 50 } }).await.unwrap();
    let mut got = Vec::new();
    d.Body.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, big[100..150].to_vec());

    // pager
    let mut p = c.NewListBlobsFlatPager("cont", azblob::ListBlobsFlatOptions { Prefix: Some("".into()), MaxResults: Some(1) });
    let mut names = vec![];
    while p.More() {
        let page = p.NextPage().await.expect("list page");
        names.extend(page.Segment.BlobItems.into_iter().map(|b| b.Name.unwrap()));
    }
    assert_eq!(names, vec!["big.bin".to_string(), "dir/small obj.bin".to_string()]);
    assert!(p.NextPage().await.unwrap_err().to_string().contains("no more pages"));

    // errors carry the service error code
    let e = match c.DownloadStream("cont", "missing", Default::default()).await {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    };
    let re = s3lite_errkit::find::<_, s3lite_gostd::vendor::azblob::azcore::ResponseError>(&e).expect("ResponseError");
    assert_eq!((re.ErrorCode.as_str(), re.StatusCode), ("BlobNotFound", 404));
    c.DeleteBlob("cont", "big.bin", Default::default()).await.expect("delete");
    assert!(c.DeleteBlob("cont", "big.bin", Default::default()).await.is_err());
}

// ---------------------------------------------------------------------------------------------
// GCS

#[derive(Clone)]
struct GcsState {
    objects: Store,
    sessions: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    base: Arc<Mutex<String>>,
    pubkey: Arc<rsa::RsaPublicKey>,
    tokenUsed: Arc<Mutex<u32>>,
}

async fn gcs_handler(State(st): State<GcsState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    let path = uri.path().to_string();
    let mut h = HeaderMap::new();
    let json = |v: serde_json::Value| (StatusCode::OK, v.to_string().into_bytes());
    if path == "/token" {
        // verify the RS256 JWT with the public key
        use rsa::signature::Verifier;
        let form: HashMap<String, String> = url::form_urlencoded::parse(&body).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let jwt = form.get("assertion").cloned().unwrap_or_default();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3, "jwt: {}", jwt);
        let sig = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        let vk = rsa::pkcs1v15::VerifyingKey::<sha2::Sha256>::new((*st.pubkey).clone());
        vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &rsa::pkcs1v15::Signature::try_from(sig.as_slice()).unwrap()).expect("JWT signature");
        let claims: serde_json::Value = serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], "sa@example.iam");
        assert!(claims["scope"].as_str().unwrap().contains("devstorage"));
        *st.tokenUsed.lock().unwrap() += 1;
        let (c, v) = json(serde_json::json!({ "access_token": "tok-123", "expires_in": 3600 }));
        return (c, h, v);
    }
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer tok-123") && !path.starts_with("/session/") {
        return (StatusCode::UNAUTHORIZED, h, br#"{"error":{"code":401,"message":"no token"}}"#.to_vec());
    }
    let obj = |p: &str| -> Option<String> { p.strip_prefix("/storage/v1/b/bkt/o/").map(|s| percent_encoding::percent_decode_str(s).decode_utf8_lossy().to_string()) };
    if method == Method::POST && path == "/upload/storage/v1/b/bkt/o" {
        match qparam(&uri, "uploadType").as_deref() {
            Some("multipart") => {
                fn find(h: &[u8], n: &[u8], from: usize) -> usize {
                    from + h[from..].windows(n.len()).position(|w| w == n).unwrap_or_else(|| panic!("separator not found from {} in {} bytes: {:?}", from, h.len(), String::from_utf8_lossy(&h[..h.len().min(300)])))
                }
                let hdrEnd = find(&body, b"\r\n\r\n", 0);
                let metaText = String::from_utf8_lossy(&body[..hdrEnd + 4 + 200.min(body.len() - hdrEnd - 4)]).to_string();
                let name = metaText.split("\"name\":\"").nth(1).unwrap().split('"').next().unwrap().to_string();
                let second = find(&body, b"\r\n\r\n", hdrEnd + 4) + 4;
                let end = body.windows(4).rposition(|w| w == b"\r\n--").unwrap();
                st.objects.lock().unwrap().insert(name, body[second..end].to_vec());
                let (c, v) = json(serde_json::json!({ "name": "ok" }));
                return (c, h, v);
            }
            Some("resumable") => {
                let meta: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let id = format!("{}", st.sessions.lock().unwrap().len());
                st.sessions.lock().unwrap().insert(id.clone(), Vec::new());
                st.objects.lock().unwrap().insert(format!("session:{}", id), meta["name"].as_str().unwrap().as_bytes().to_vec());
                h.insert("location", HeaderValue::from_str(&format!("{}/session/{}", st.base.lock().unwrap(), id)).unwrap());
                return (StatusCode::OK, h, Vec::new());
            }
            _ => return (StatusCode::BAD_REQUEST, h, Vec::new()),
        }
    }
    if method == Method::PUT && path.starts_with("/session/") {
        let id = path.trim_start_matches("/session/").to_string();
        let cr = headers.get("content-range").unwrap().to_str().unwrap().to_string();
        let mut sessions = st.sessions.lock().unwrap();
        let buf = sessions.get_mut(&id).unwrap();
        buf.extend_from_slice(&body);
        let total = cr.rsplit('/').next().unwrap();
        if total == "*" {
            return (StatusCode::PERMANENT_REDIRECT, h, Vec::new());
        }
        assert_eq!(total.parse::<usize>().unwrap(), buf.len(), "content-range {}", cr);
        let name = String::from_utf8(st.objects.lock().unwrap().get(&format!("session:{}", id)).cloned().unwrap()).unwrap();
        let data = buf.clone();
        drop(sessions);
        st.objects.lock().unwrap().insert(name, data);
        return (StatusCode::OK, h, b"{}".to_vec());
    }
    if method == Method::GET && path == "/storage/v1/b/bkt/o" {
        let prefix = qparam(&uri, "prefix").unwrap_or_default();
        let mut names: Vec<String> = st.objects.lock().unwrap().keys().filter(|k| !k.starts_with("session:") && k.starts_with(&prefix)).cloned().collect();
        names.sort();
        let max: usize = qparam(&uri, "maxResults").and_then(|v| v.parse().ok()).unwrap_or(1000);
        let start: usize = qparam(&uri, "pageToken").and_then(|v| v.parse().ok()).unwrap_or(0);
        let page: Vec<serde_json::Value> = names.iter().skip(start).take(max).map(|n| serde_json::json!({ "name": n, "bucket": "bkt", "size": "3" })).collect();
        let mut v = serde_json::json!({ "items": page });
        if start + max < names.len() {
            v["nextPageToken"] = serde_json::json!((start + max).to_string());
        }
        let (c, b) = json(v);
        return (c, h, b);
    }
    if let Some(name) = obj(&path) {
        let objects = st.objects.lock().unwrap();
        let found = objects.get(&name).cloned();
        return match (method.as_str(), found) {
            ("GET", Some(b)) if qparam(&uri, "alt").as_deref() == Some("media") => {
                if let Some(r) = headers.get("range").and_then(|v| v.to_str().ok()) {
                    let (s, e) = r.trim_start_matches("bytes=").split_once('-').unwrap();
                    let s: usize = s.parse().unwrap();
                    let e: usize = if e.is_empty() { b.len() - 1 } else { e.parse().unwrap() };
                    return (StatusCode::PARTIAL_CONTENT, h, b[s..=e.min(b.len() - 1)].to_vec());
                }
                (StatusCode::OK, h, b)
            }
            ("GET", Some(b)) => {
                let (c, v) = json(serde_json::json!({ "name": name, "bucket": "bkt", "size": b.len().to_string(), "contentType": "application/octet-stream", "metadata": { "a": "b" } }));
                (c, h, v)
            }
            ("DELETE", Some(_)) => {
                drop(objects);
                st.objects.lock().unwrap().remove(&name);
                (StatusCode::NO_CONTENT, h, Vec::new())
            }
            (_, None) => (StatusCode::NOT_FOUND, h, br#"{"error":{"code":404,"message":"No such object"}}"#.to_vec()),
            _ => (StatusCode::BAD_REQUEST, h, Vec::new()),
        };
    }
    (StatusCode::NOT_FOUND, h, Vec::new())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gcs_json_api_client() {
    use rsa::pkcs8::EncodePrivateKey;
    let mut rng = rand::thread_rng();
    let key = rsa::RsaPrivateKey::new(&mut rng, 2048).unwrap();
    let st = GcsState {
        objects: Default::default(),
        sessions: Default::default(),
        base: Default::default(),
        pubkey: Arc::new(rsa::RsaPublicKey::from(&key)),
        tokenUsed: Default::default(),
    };
    let ep = serve(Router::new().fallback(gcs_handler).layer(axum::extract::DefaultBodyLimit::disable()).with_state(st.clone())).await;
    *st.base.lock().unwrap() = ep.clone();
    let creds = serde_json::json!({
        "type": "service_account",
        "client_email": "sa@example.iam",
        "private_key": key.to_pkcs8_pem(rsa::pkcs8::LineEnding::LF).unwrap().to_string(),
        "token_uri": format!("{}/token", ep),
    });
    let c = storage::NewClient(vec![option::WithCredentialsJSON(creds.to_string().into_bytes()), option::WithScopes(storage::ScopeReadWrite), option::WithEndpoint(&ep)]).await.expect("client");

    // small object (multipart upload)
    let mut w = c.Bucket("bkt").Object("dir/a b.bin").NewWriter();
    w.Metadata = [("a".to_string(), "b".to_string())].into();
    let small = data(5000);
    w.write_all(&small).await.unwrap();
    w.Close().await.expect("close small");
    let attrs = c.Bucket("bkt").Object("dir/a b.bin").Attrs().await.expect("attrs");
    assert_eq!((attrs.Size, attrs.Metadata.get("a").map(|s| s.as_str())), (5000, Some("b")));

    // large object (resumable, 8MiB chunks)
    let big = data(20 * 1024 * 1024 + 3);
    let mut w = c.Bucket("bkt").Object("big.bin").NewWriter();
    for chunk in big.chunks(1 << 20) {
        w.write_all(chunk).await.unwrap();
    }
    w.Close().await.expect("close big");
    assert_eq!(st.objects.lock().unwrap().get("big.bin").unwrap(), &big);

    // reads
    let mut r = c.Bucket("bkt").Object("dir/a b.bin").NewReader().await.unwrap();
    let mut got = Vec::new();
    r.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, small);
    let mut r = c.Bucket("bkt").Object("big.bin").ReadCompressed(true).NewRangeReader(1000, 64).await.unwrap();
    assert_eq!(r.Size(), 64);
    let mut got = Vec::new();
    r.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, big[1000..1064].to_vec());

    // listing through the pager
    let it = c.Bucket("bkt").Objects(storage::Query { Prefix: "".into(), ..Default::default() });
    let mut pager = s3lite_gostd::vendor::storage::iterator::NewPager(it, 1, "");
    let mut first = Vec::new();
    let tok = pager.NextPage(&mut first).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_ne!(tok, "");
    let mut second = Vec::new();
    pager.NextPage(&mut second).await.unwrap();
    assert_eq!((first[0].Name.as_str(), second[0].Name.as_str()), ("big.bin", "dir/a b.bin"));

    // errors
    let e = c.Bucket("bkt").Object("missing").NewReader().await.err().expect("missing");
    assert_eq!(e.to_string(), storage::ErrObjectNotExist);
    c.Bucket("bkt").Object("big.bin").Delete().await.expect("delete");
    assert!(c.Bucket("bkt").Object("big.bin").Attrs().await.is_err());
    // the token was fetched once and cached
    assert_eq!(*st.tokenUsed.lock().unwrap(), 1);
}
