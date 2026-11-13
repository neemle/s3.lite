//! Minimal multipart/form-data reader for the console upload endpoint (one file part per request).
use super::backend::BackendError;

/// FilePart is the first part of a multipart body.
pub struct FilePart {
    pub filename: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// boundary extracts the boundary parameter from a multipart/form-data Content-Type.
pub fn boundary(content_type: &str) -> Option<String> {
    let lower = content_type.to_ascii_lowercase();
    if !lower.trim_start().starts_with("multipart/form-data") {
        return None;
    }
    let idx = lower.find("boundary=")?;
    let raw = content_type[idx + "boundary=".len()..].split(';').next()?.trim();
    let b = raw.trim_matches('"');
    if b.is_empty() { None } else { Some(b.to_string()) }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > hay.len() {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn rfind(hay: &[u8], needle: &[u8], not_before: usize) -> Option<usize> {
    let pos = hay.windows(needle.len()).rposition(|w| w == needle)?;
    if pos >= not_before { Some(pos) } else { None }
}

fn header_param(headers: &str, header: &str, param: &str) -> String {
    for line in headers.split("\r\n") {
        if !line.to_ascii_lowercase().starts_with(header) {
            continue;
        }
        let key = format!("{}=\"", param);
        if let Some(i) = line.find(&key) {
            let rest = &line[i + key.len()..];
            return rest.split('"').next().unwrap_or("").to_string();
        }
    }
    String::new()
}

fn header_value(headers: &str, header: &str) -> String {
    for line in headers.split("\r\n") {
        if line.to_ascii_lowercase().starts_with(header) {
            return line[header.len()..].trim().to_string();
        }
    }
    String::new()
}

fn malformed() -> BackendError {
    BackendError::bad_request("malformed multipart body")
}

/// first_part returns the first part of `body`.
pub fn first_part(body: &[u8], boundary: &str) -> Result<FilePart, BackendError> {
    let delim = format!("--{}", boundary);
    let start = find(body, delim.as_bytes(), 0).ok_or_else(malformed)?;
    let head_start = find(body, b"\r\n", start).ok_or_else(malformed)? + 2;
    let head_end = find(body, b"\r\n\r\n", head_start.saturating_sub(2)).ok_or_else(malformed)?;
    let data_start = head_end + 4;
    let end_marker = format!("\r\n{}", delim);
    let data_end = rfind(body, end_marker.as_bytes(), data_start).ok_or_else(malformed)?;
    let headers = String::from_utf8_lossy(&body[head_start.min(head_end)..head_end]).into_owned();
    Ok(FilePart {
        filename: header_param(&headers, "content-disposition:", "filename"),
        content_type: header_value(&headers, "content-type:"),
        data: body[data_start..data_end].to_vec(),
    })
}
