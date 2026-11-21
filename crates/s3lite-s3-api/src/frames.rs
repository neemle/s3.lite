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
        let total = u32::from_be_bytes(self.pending.get(..4)?.try_into().ok()?) as usize;
        if total < PRELUDE + TRAILER || self.pending.len() < total {
            return None;
        }
        Some(self.pending.drain(..total).collect())
    }
}

/// One frame as a typed event; a frame this decoder does not know produces nothing.
fn decode(frame: &[u8]) -> Option<S3Result<SelectObjectContentEvent>> {
    let headers_len = u32::from_be_bytes(frame.get(4..8)?.try_into().ok()?) as usize;
    let headers = parse_headers(frame.get(PRELUDE..PRELUDE + headers_len)?)?;
    let payload = frame.get(PRELUDE + headers_len..frame.len() - TRAILER)?;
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
    while !block.is_empty() {
        let name_len = usize::from(*block.first()?);
        let name = block.get(1..1 + name_len)?;
        let rest = block.get(1 + name_len..)?;
        let value_len = usize::from(u16::from_be_bytes(rest.get(1..3)?.try_into().ok()?));
        let value = rest.get(3..3 + value_len)?;
        headers.insert(String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(value).into_owned());
        block = rest.get(3 + value_len..)?;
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
    let from = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let len = xml.get(from..)?.find('<')?;
    xml.get(from..from + len)?.trim().parse().ok()
}

#[cfg(test)]
mod tests;
