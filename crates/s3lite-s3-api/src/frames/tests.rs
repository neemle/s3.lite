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

#[test]
fn progress_continuation_and_frames_nobody_knows() {
    let xml = b"<Progress><BytesScanned>1</BytesScanned><BytesProcessed>2</BytesProcessed><BytesReturned>3</BytesReturned></Progress>";
    let mut bytes = frame(&[(":message-type", "event"), (":event-type", "Progress")], xml);
    bytes.extend(frame(&[(":message-type", "event"), (":event-type", "Cont")], b""));
    bytes.extend(frame(&[(":message-type", "event"), (":event-type", "Surprise")], b"?"));
    bytes.extend(frame(&[(":message-type", "event"), (":event-type", "End")], b""));
    let events = FrameDecoder::default().push(&bytes);
    let Some(Ok(SelectObjectContentEvent::Progress(progress))) = events.first() else { panic!("progress expected") };
    let details = progress.details.as_ref().expect("details");
    assert_eq!((details.bytes_scanned, details.bytes_processed, details.bytes_returned), (Some(1), Some(2), Some(3)));
    assert!(matches!(events.get(1), Some(Ok(SelectObjectContentEvent::Cont(_)))));
    assert!(matches!(events.get(2), Some(Ok(SelectObjectContentEvent::End(_)))), "a frame of an unknown kind is dropped: {}", events.len());
    assert_eq!(events.len(), 3);
}
