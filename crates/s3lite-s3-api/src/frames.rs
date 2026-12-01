//! The select engine writes its answer as AWS event-stream frames (prelude, headers, payload, CRCs) to a response writer.
//! s3s owns that framing for its typed `SelectObjectContentEvent` stream, so the frames the engine writes are decoded
//! back into typed events here and s3s frames them again (records, stats, progress, continuation, end, and the error
//! frame as a stream error).
use bytes::Bytes;
use s3s::dto::{
    ContinuationEvent, EndEvent, Progress, ProgressEvent, RecordsEvent, SelectObjectContentEvent, Stats, StatsEvent,
};
use s3s::{S3Error, S3ErrorCode, S3Result};
use std::collections::HashMap;

/// Bytes before the headers: total length, headers length and the CRC of those two.
const PRELUDE: usize = 12;
/// The CRC of the whole message at its end.
const TRAILER: usize = 4;

/// Collects the bytes the engine writes and cuts them into complete frames.
#[derive(Default)]
pub(crate) struct FrameDecoder {
    pending: Vec<u8>,
}

impl FrameDecoder {
    /// Adds written bytes; returns the events of the frames that are complete now (a frame may span several writes).
    pub(crate) fn push(&mut self, data: &[u8]) -> Vec<S3Result<SelectObjectContentEvent>> {
        self.pending.extend_from_slice(data);
        let mut events = Vec::new();
        while let Some(frame) = self.next_frame() {
            events.extend(decode(&frame));
        }
        events
    }

    fn next_frame(&mut self) -> Option<Vec<u8>> {
        let &[a, b, c, d, ..] = self.pending.as_slice() else { return None };
        let total = u32::from_be_bytes([a, b, c, d]) as usize;
        // The SELECT engine always includes the prelude and trailer in its declared length.
        if self.pending.len() < total {
            return None;
        }
        Some(self.pending.drain(..total).collect())
    }
}

/// One frame as a typed event; a frame this decoder does not know produces nothing.
fn decode(frame: &[u8]) -> Option<S3Result<SelectObjectContentEvent>> {
    // a frame is at least a prelude and a trailer long (`next_frame` cuts nothing shorter)
    let headers_len = u32::from_be_bytes([frame[4], frame[5], frame[6], frame[7]]) as usize;
    let (headers, payload) = frame[PRELUDE..frame.len() - TRAILER].split_at_checked(headers_len)?;
    let headers = parse_headers(headers)?;
    let kind = |name: &str| headers.get(name).map(String::as_str);
    if kind(":message-type") == Some("error") {
        return Some(Err(error_of(kind(":error-code")?, kind(":error-message").unwrap_or_default())));
    }
    event_of(kind(":event-type")?, payload).map(Ok)
}

fn event_of(kind: &str, payload: &[u8]) -> Option<SelectObjectContentEvent> {
    Some(match kind {
        "Records" => SelectObjectContentEvent::Records(RecordsEvent { payload: Some(Bytes::copy_from_slice(payload)) }),
        "Stats" => SelectObjectContentEvent::Stats(StatsEvent { details: Some(stats_of(payload)) }),
        "Progress" => SelectObjectContentEvent::Progress(ProgressEvent { details: Some(progress_of(payload)) }),
        "Cont" => SelectObjectContentEvent::Cont(ContinuationEvent {}),
        "End" => SelectObjectContentEvent::End(EndEvent {}),
        _ => return None,
    })
}

/// The header block: per header a one-byte name length, the name, the value type (7: string), a two-byte value length and
/// the value.
fn parse_headers(mut block: &[u8]) -> Option<HashMap<String, String>> {
    let mut headers = HashMap::new();
    while let Some((&name_len, rest)) = block.split_first() {
        let (name, rest) = rest.split_at_checked(usize::from(name_len))?;
        let (_value_type, rest) = rest.split_first()?;
        let (length, rest) = rest.split_at_checked(2)?;
        let (value, rest) = rest.split_at_checked(usize::from(u16::from_be_bytes([length[0], length[1]])))?;
        headers.insert(String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(value).into_owned());
        block = rest;
    }
    Some(headers)
}

fn error_of(code: &str, message: &str) -> S3Error {
    let code = S3ErrorCode::from_bytes(code.as_bytes()).unwrap_or(S3ErrorCode::InternalError);
    S3Error::with_message(code, message.to_string())
}

/// The scanned, processed and returned bytes of the document of a stats or a progress message.
fn counters(payload: &[u8]) -> (Option<i64>, Option<i64>, Option<i64>) {
    let xml = String::from_utf8_lossy(payload);
    (number(&xml, "BytesScanned"), number(&xml, "BytesProcessed"), number(&xml, "BytesReturned"))
}

fn stats_of(payload: &[u8]) -> Stats {
    let (bytes_scanned, bytes_processed, bytes_returned) = counters(payload);
    Stats { bytes_scanned, bytes_processed, bytes_returned }
}

fn progress_of(payload: &[u8]) -> Progress {
    let (bytes_scanned, bytes_processed, bytes_returned) = counters(payload);
    Progress { bytes_scanned, bytes_processed, bytes_returned }
}

/// The number inside `<tag>..</tag>` of the small, flat documents of the stats and progress messages.
fn number(xml: &str, tag: &str) -> Option<i64> {
    let (_, after) = xml.split_once(&format!("<{tag}>"))?;
    let (text, _) = after.split_once('<')?;
    text.trim().parse().ok()
}

#[cfg(test)]
pub(crate) mod tests;
