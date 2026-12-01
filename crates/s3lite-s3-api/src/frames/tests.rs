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
fn a_frame_shorter_than_the_prelude_and_trailer_is_not_decoded() {
    let mut bytes = (15u32).to_be_bytes().to_vec();
    bytes.extend_from_slice(&[0; 11]);
    assert_eq!(bytes.len(), 15);
    assert!(FrameDecoder::default().push(&bytes).is_empty());
}

#[test]
fn a_header_length_that_consumes_the_trailer_has_no_payload_slice() {
    let mut bytes = frame(&[(":message-type", "event"), (":event-type", "End")], b"");
    let declared_headers_len = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) + TRAILER as u32;
    bytes[4..8].copy_from_slice(&declared_headers_len.to_be_bytes());
    assert!(FrameDecoder::default().push(&bytes).is_empty());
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
fn a_partial_error_frame_waits_for_completion_and_preserves_unknown_codes() {
    let bytes = frame(&[(":message-type", "error"), (":error-code", "NotAStandardCode")], b"");
    let mut decoder = FrameDecoder::default();
    assert!(decoder.push(&bytes[..bytes.len() - 1]).is_empty(), "a frame without its final trailer byte is incomplete");
    let events = decoder.push(&bytes[bytes.len() - 1..]);
    let Some(Err(error)) = events.first() else { panic!("the completed error frame should be surfaced") };
    assert_eq!(*error.code(), S3ErrorCode::from_bytes(b"NotAStandardCode").unwrap());
    assert_eq!(error.message(), Some(""), "an omitted error message defaults to empty");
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

#[test]
fn frames_that_are_cut_wrong_are_dropped_and_do_not_stop_the_ones_after_them() {
    let mut decoder = FrameDecoder::default();
    // the headers are longer than the frame
    let mut bytes = frame(&[(":message-type", "event"), (":event-type", "End")], b"");
    bytes[4..8].copy_from_slice(&1000u32.to_be_bytes());
    // the payload would start behind the end of the frame
    let mut short = frame(&[(":message-type", "event"), (":event-type", "End")], b"");
    let headers_len = u32::from_be_bytes([short[4], short[5], short[6], short[7]]) + 3;
    short[4..8].copy_from_slice(&headers_len.to_be_bytes());
    bytes.extend(short);
    // an event without a kind, an error without a code
    bytes.extend(frame(&[(":message-type", "event")], b""));
    bytes.extend(frame(&[(":message-type", "error")], b""));
    // headers that stop in the middle: after the length of a name, of a name, of a type, of a length, of a value
    for cut in [1usize, 2, 4, 5, 6, 8, 9] {
        let mut broken = vec![5u8];
        broken.extend_from_slice(b"abcde");
        broken.push(7);
        broken.extend_from_slice(&3u16.to_be_bytes());
        broken.extend_from_slice(b"xyz");
        broken.truncate(cut.min(broken.len()));
        let total = PRELUDE + broken.len() + TRAILER;
        let mut one = (total as u32).to_be_bytes().to_vec();
        one.extend_from_slice(&(broken.len() as u32).to_be_bytes());
        one.extend_from_slice(&[0; 4]);
        one.extend_from_slice(&broken);
        one.extend_from_slice(&[0; 4]);
        bytes.extend(one);
    }
    bytes.extend(frame(&[(":message-type", "event"), (":event-type", "End")], b""));
    let events = decoder.push(&bytes);
    assert!(matches!(events.last(), Some(Ok(SelectObjectContentEvent::End(_)))), "{}", events.len());
}

#[test]
fn the_counters_of_a_document_that_is_cut_or_has_no_number_are_nothing() {
    assert_eq!(number("<S><A>5</A></S>", "A"), Some(5));
    assert_eq!(number("<S><A>five</A></S>", "A"), None);
    assert_eq!(number("<S><B>5</B></S>", "A"), None);
    assert_eq!(number("<S><A>5", "A"), None);
}
