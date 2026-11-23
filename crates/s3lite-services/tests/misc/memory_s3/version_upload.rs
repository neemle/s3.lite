use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::request::Request;
use crate::memory_s3::stored_version::StoredVersion;
use crate::memory_s3::bucket::Bucket;
use crate::memory_s3::upload::Upload;
use crate::memory_s3::state::State;
use crate::memory_s3::version_object::{delete_object, get_object, get_tagging, list_objects, list_versions, payload};
use crate::memory_s3::percent_date::{fingerprint, percent_decode, xml_values};
use crate::memory_s3::reply::Reply;

pub(super) fn store_version(bucket: &mut Bucket, key: &str, version: StoredVersion) {
    let versions = bucket.objects.entry(key.to_string()).or_default();
    if bucket.versioned {
        versions.retain(|existing| existing.version_id != version.version_id);
    } else {
        versions.clear();
    }
    versions.insert(0, version);
}

// ---------------------------------------------------------------------------------------------------------------------
// the server

/// Accepts connections until the listener fails; every connection is served on a task of its own.
pub(super) async fn accept_loop(listener: TcpListener, shared: Arc<Mutex<State>>) {
    loop {
        let Ok((socket, _)) = listener.accept().await else { return };
        let connection_state = shared.clone();
        tokio::spawn(async move {
            let _ = serve(socket, connection_state).await;
        });
    }
}

/// Reads up to the blank line after the head of a request; returns the head and the bytes of the body that came along.
async fn read_head(socket: &mut tokio::net::TcpStream) -> std::io::Result<Option<(String, Vec<u8>)>> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let head_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position;
        }
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    Ok(Some((String::from_utf8_lossy(&buffer[..head_end]).to_string(), buffer[head_end + 4..].to_vec())))
}

/// Reads one request; `None` when the peer closed the connection before the head was complete.
async fn read_request(socket: &mut tokio::net::TcpStream) -> std::io::Result<Option<Request>> {
    let Some((head, mut body)) = read_head(socket).await? else { return Ok(None) };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines.filter_map(|line| line.split_once(':').map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))).collect();
    let length: usize = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut chunk = [0u8; 16 * 1024];
    while body.len() < length {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    let (path, raw_query) = target.split_once('?').map_or((target.clone(), String::new()), |(path, query)| (path.to_string(), query.to_string()));
    let query = raw_query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').map_or_else(|| (percent_decode(pair), String::new()), |(key, value)| (percent_decode(key), percent_decode(value))))
        .collect();
    Ok(Some(Request { method, path, query, headers, body }))
}

/// Writes the reply (without its body for a HEAD) and closes the connection.
async fn write_reply(socket: &mut tokio::net::TcpStream, method: &str, reply: Reply) -> std::io::Result<()> {
    let announced = reply.announce.unwrap_or(reply.body.len());
    let mut out = format!("HTTP/1.1 {} Status\r\n", reply.status);
    for (name, value) in &reply.headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {announced}\r\nConnection: close\r\n\r\n"));
    socket.write_all(out.as_bytes()).await?;
    if method != "HEAD" {
        socket.write_all(&reply.body).await?;
    }
    socket.flush().await?;
    let _ = socket.shutdown().await;
    Ok(())
}

async fn serve(mut socket: tokio::net::TcpStream, state: Arc<Mutex<State>>) -> std::io::Result<()> {
    let Some(request) = read_request(&mut socket).await? else { return Ok(()) };
    let method = request.method.clone();
    let reply = handle(&state, request);
    write_reply(&mut socket, &method, reply).await
}

fn handle(state: &Arc<Mutex<State>>, request: Request) -> Reply {
    let mut state = state.lock().unwrap();
    state.log.push(request.clone());
    if let Some(index) = state.rules.iter().position(|rule| rule.matches(&request)) {
        let rule = state.rules[index].clone();
        if let Some(left) = state.rules[index].times.as_mut() {
            *left -= 1;
            if *left == 0 {
                state.rules.remove(index);
            }
        }
        return Reply::error(rule.status, &rule.code, "injected failure");
    }
    let path = percent_decode(request.path.trim_start_matches('/'));
    let (bucket, key) = path.split_once('/').map_or((path.clone(), String::new()), |(bucket, key)| (bucket.to_string(), key.to_string()));
    if !state.buckets.contains_key(&bucket) {
        return Reply::error(404, "NoSuchBucket", "The specified bucket does not exist");
    }
    if key.is_empty() {
        return bucket_level(&mut state, &request, &bucket);
    }
    object_level(&mut state, &request, &bucket, &key)
}

fn bucket_level(state: &mut State, request: &Request, bucket: &str) -> Reply {
    match request.method.as_str() {
        "GET" if request.has_query("versioning") => {
            let status = if state.buckets[bucket].versioned { "<Status>Enabled</Status>" } else { "" };
            Reply::xml(200, &format!("<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{status}</VersioningConfiguration>"))
        }
        "GET" if request.has_query("location") => Reply::xml(200, "<LocationConstraint xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"></LocationConstraint>"),
        "GET" if request.has_query("versions") => list_versions(state, request, bucket),
        "GET" => list_objects(state, request, bucket),
        "HEAD" => Reply::new(200),
        _ => Reply::error(405, "MethodNotAllowed", "unsupported by the fake"),
    }
}

fn object_level(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    match request.method.as_str() {
        "POST" if request.has_query("uploads") => start_upload(state, request, bucket, key),
        "POST" if request.has_query("uploadId") => complete_upload(state, request, bucket, key),
        "DELETE" if request.has_query("uploadId") => abort_upload(state, request),
        "PUT" if request.has_query("uploadId") && request.has_query("partNumber") => upload_part(state, request),
        "PUT" => put_object(state, request, bucket, key),
        "POST" => Reply::new(200),
        "GET" if request.has_query("tagging") => get_tagging(state, request, bucket, key),
        "GET" | "HEAD" => get_object(state, request, bucket, key),
        "DELETE" => delete_object(state, request, bucket, key),
        _ => Reply::error(405, "MethodNotAllowed", "unsupported by the fake"),
    }
}

fn start_upload(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    state.next_id += 1;
    let upload_id = format!("upload-{}", state.next_id);
    let (content_type, headers) = stored_headers(request);
    state.uploads.insert(upload_id.clone(), Upload { parts: BTreeMap::new(), content_type, headers });
    Reply::xml(200, &format!("<InitiateMultipartUploadResult><Bucket>{bucket}</Bucket><Key>{key}</Key><UploadId>{upload_id}</UploadId></InitiateMultipartUploadResult>"))
}

fn abort_upload(state: &mut State, request: &Request) -> Reply {
    let upload_id = request.query_value("uploadId").unwrap_or_default().to_string();
    state.uploads.remove(&upload_id);
    state.aborted_uploads.push(upload_id);
    Reply::new(204)
}

fn upload_part(state: &mut State, request: &Request) -> Reply {
    let number: u32 = request.query_value("partNumber").and_then(|value| value.parse().ok()).unwrap_or(0);
    let data = payload(request);
    let etag = fingerprint(&data);
    match state.uploads.get_mut(request.query_value("uploadId").unwrap_or_default()) {
        Some(upload) => {
            upload.parts.insert(number, data);
            Reply::new(200).header("ETag", &format!("\"{etag}\""))
        }
        None => Reply::error(404, "NoSuchUpload", "no such upload"),
    }
}

/// The content type and the headers a read of the object reports, from the headers of the request that stores it.
fn stored_headers(request: &Request) -> (String, Vec<(String, String)>) {
    let kept = |name: &str| {
        name.starts_with("x-amz-meta-")
            || name.starts_with("x-amz-object-lock-")
            || matches!(name, "content-encoding" | "cache-control" | "content-disposition" | "content-language" | "expires" | "x-amz-storage-class")
    };
    let headers = request
        .headers
        .iter()
        .filter(|(name, _)| kept(name))
        .filter_map(|(name, value)| {
            if name != "content-encoding" {
                return Some((name.clone(), value.clone()));
            }
            // the framing of a signed streaming upload is not an encoding of the object
            let encoding = value.replace("aws-chunked,", "").replace("aws-chunked", "");
            (!encoding.is_empty()).then(|| (name.clone(), encoding))
        })
        .collect();
    (request.header("content-type").unwrap_or("application/octet-stream").to_string(), headers)
}

fn put_object(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let data = payload(request);
    let (content_type, headers) = stored_headers(request);
    state.next_id += 1;
    let version_id = if state.buckets[bucket].versioned { format!("version-{}", state.next_id) } else { String::new() };
    let version = StoredVersion {
        version_id: version_id.clone(),
        parts: vec![data],
        delete_marker: false,
        content_type,
        headers,
        tags: request.header("x-amz-tagging").unwrap_or_default().to_string(),
        modified_unix: 1_700_000_000,
        ..Default::default()
    };
    let etag = version.etag();
    store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
    let reply = Reply::new(200).header("ETag", &format!("\"{etag}\""));
    if version_id.is_empty() { reply } else { reply.header("x-amz-version-id", &version_id) }
}

fn complete_upload(state: &mut State, request: &Request, bucket: &str, key: &str) -> Reply {
    let upload_id = request.query_value("uploadId").unwrap_or_default().to_string();
    let body = String::from_utf8_lossy(&request.body).to_string();
    let order: Vec<u32> = xml_values(&body, "PartNumber").iter().filter_map(|number| number.parse().ok()).collect();
    let Some(upload) = state.uploads.remove(&upload_id) else {
        return Reply::error(404, "NoSuchUpload", "no such upload");
    };
    let mut parts = Vec::new();
    for number in &order {
        match upload.parts.get(number) {
            Some(part) => parts.push(part.clone()),
            None => return Reply::error(400, "InvalidPart", "a part is missing"),
        }
    }
    state.next_id += 1;
    let version_id = if state.buckets[bucket].versioned { format!("version-{}", state.next_id) } else { String::new() };
    let version = StoredVersion { version_id: version_id.clone(), parts, content_type: upload.content_type, headers: upload.headers, modified_unix: 1_700_000_000, ..Default::default() };
    let etag = version.etag();
    store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
    let reply = Reply::xml(
        200,
        &format!("<CompleteMultipartUploadResult><Location>http://fake/{bucket}/{key}</Location><Bucket>{bucket}</Bucket><Key>{key}</Key><ETag>&quot;{etag}&quot;</ETag></CompleteMultipartUploadResult>"),
    );
    if version_id.is_empty() { reply } else { reply.header("x-amz-version-id", &version_id) }
}

pub(super) fn find_version<'a>(state: &'a State, bucket: &str, key: &str, version_id: Option<&str>) -> Option<&'a StoredVersion> {
    let versions = state.buckets.get(bucket)?.objects.get(key)?;
    match version_id {
        Some(wanted) => versions.iter().find(|version| version.version_id == wanted || (wanted == "null" && version.version_id.is_empty())),
        None => versions.first(),
    }
}
