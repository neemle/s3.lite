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

fn stats_of(payload: &[u8]) -> Stats {
    let xml = String::from_utf8_lossy(payload);
    Stats {
        bytes_scanned: number(&xml, "BytesScanned"),
        bytes_processed: number(&xml, "BytesProcessed"),
        bytes_returned: number(&xml, "BytesReturned"),
    }
}

fn progress_of(payload: &[u8]) -> Progress {
    let xml = String::from_utf8_lossy(payload);
    Progress {
        bytes_scanned: number(&xml, "BytesScanned"),
        bytes_processed: number(&xml, "BytesProcessed"),
        bytes_returned: number(&xml, "BytesReturned"),
    }
}

/// The number inside `<tag>..</tag>` of the small, flat documents of the stats and progress messages.
fn number(xml: &str, tag: &str) -> Option<i64> {
    let from = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let len = xml.get(from..)?.find('<')?;
    xml.get(from..from + len)?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame as the engine writes it (CRCs are not read by the decoder).
    fn frame(headers: &[(&str, &str)], payload: &[u8]) -> Vec<u8> {
        let mut block = Vec::new();
        for (name, value) in headers {
            block.push(name.len() as u8);
            block.extend_from_slice(name.as_bytes());
            block.push(7);
            block.extend_from_slice(&(value.len() as u16).to_be_bytes());
            block.extend_from_slice(value.as_bytes());
        }
        let total = PRELUDE + block.len() + payload.len() + TRAILER;
        let mut out = (total as u32).to_be_bytes().to_vec();
        out.extend_from_slice(&(block.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&block);
        out.extend_from_slice(payload);
        out.extend_from_slice(&[0; 4]);
        out
    }

    #[test]
    fn records_split_across_writes() {
        let bytes = frame(&[(":message-type", "event"), (":event-type", "Records")], b"a,b\n");
        let mut decoder = FrameDecoder::default();
        assert!(decoder.push(&bytes[..10]).is_empty());
        let events = decoder.push(&bytes[10..]);
        assert!(matches!(events.as_slice(), [Ok(SelectObjectContentEvent::Records(records))] if records.payload.as_deref() == Some(&b"a,b\n"[..])));
    }

    #[test]
    fn stats_and_error() {
        let xml = b"<Stats><BytesScanned>7</BytesScanned><BytesProcessed>8</BytesProcessed><BytesReturned>9</BytesReturned></Stats>";
        let mut bytes = frame(&[(":message-type", "event"), (":event-type", "Stats")], xml);
        bytes.extend(frame(&[(":message-type", "error"), (":error-code", "InternalError"), (":error-message", "boom")], b""));
        let events = FrameDecoder::default().push(&bytes);
        let Some(Ok(SelectObjectContentEvent::Stats(stats))) = events.first() else { panic!("stats expected") };
        let details = stats.details.as_ref().expect("details");
        assert_eq!((details.bytes_scanned, details.bytes_processed, details.bytes_returned), (Some(7), Some(8), Some(9)));
        assert!(matches!(events.get(1), Some(Err(error)) if error.message() == Some("boom")));
    }
}
