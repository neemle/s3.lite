use parking_lot::Mutex as PMutex;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::ResponseSink;
use crate::internal::s3select::select::BUF_POOL;
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::Duration;
use std::io::Write;
use tokio::time::{Instant, interval_at};
use crate::internal::s3select::message::bytes_buffer::BytesBuffer;
use crate::internal::s3select::message::constants::{BUF_LENGTH, PROGRESS_HEADER, RECORDS_HEADER, STATS_HEADER};
use crate::internal::s3select::message::progress_source::ProgressSource;
use crate::internal::s3select::message::message_writer::MessageWriter;

/// A message is in the format specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-frame-overview.png
/// hence the calculation is made accordingly.
pub(crate) fn total_byte_length(header_length: usize, payload_length: usize) -> usize {
    4 + 4 + 4 + header_length + payload_length + 4
}

pub(crate) fn gen_message(header: &[u8], payload: &[u8]) -> Vec<u8> {
    let header_length = header.len();
    let payload_length = payload.len();
    let total_length = total_byte_length(header_length, payload_length);

    let mut buffer: Vec<u8> = Vec::new();
    buffer.extend_from_slice(&(total_length as u32).to_be_bytes());
    buffer.extend_from_slice(&(header_length as u32).to_be_bytes());
    let prelude = buffer.clone();
    buffer.extend_from_slice(&crc32fast::hash(&prelude).to_be_bytes());
    buffer.extend_from_slice(header);
    // if payload != nil
    buffer.extend_from_slice(payload);
    let message = buffer.clone();
    buffer.extend_from_slice(&crc32fast::hash(&message).to_be_bytes());

    buffer
}

/// newRecordsMessage - creates new Records Message which can contain a single record, partial records,
/// or multiple records. Depending on the size of the result, a response can contain one or more of these messages.
///
/// Header specification
/// Records messages contain three headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-record.png
///
/// Payload specification
/// Records message payloads can contain a single record, partial records, or multiple records.
pub(crate) fn new_records_message(payload: &[u8]) -> Vec<u8> {
    gen_message(RECORDS_HEADER, payload)
}

/// payloadLenForMsgLen computes the length of the payload in a record
/// message given the total length of the message.
pub(crate) fn payload_len_for_msg_len(message_length: usize) -> usize {
    let header_length = RECORDS_HEADER.len();
    
    message_length - 4 - 4 - 4 - header_length - 4
}

/// newProgressMessage - creates new Progress Message. S3 periodically sends this message, if requested.
/// It contains information about the progress of a query that has started but has not yet completed.
///
/// Header specification:
/// Progress messages contain three headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-progress.png
///
/// Payload specification:
/// Progress message payload is an XML document containing information about the progress of a request.
///   - BytesScanned => Number of bytes that have been processed before being uncompressed (if the file is compressed).
///   - BytesProcessed => Number of bytes that have been processed after being uncompressed (if the file is compressed).
///   - BytesReturned => Current number of bytes of records payload data returned by S3.
///
/// For uncompressed files, BytesScanned and BytesProcessed are equal.
///
/// Example:
///
/// <?xml version="1.0" encoding="UTF-8"?>
/// <Progress>
///
///	<BytesScanned>512</BytesScanned>
///	<BytesProcessed>1024</BytesProcessed>
///	<BytesReturned>1024</BytesReturned>
///
/// </Progress>
pub(crate) fn new_progress_message(bytes_scanned: i64, bytes_processed: i64, bytes_returned: i64) -> Vec<u8> {
    let payload = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Progress><BytesScanned>{bytes_scanned}</BytesScanned><BytesProcessed>{bytes_processed}</BytesProcessed><BytesReturned>{bytes_returned}</BytesReturned></Stats>"
    )
    .into_bytes();
    gen_message(PROGRESS_HEADER, &payload)
}

/// newStatsMessage - creates new Stats Message. S3 sends this message at the end of the request.
/// It contains statistics about the query.
///
/// Header specification:
/// Stats messages contain three headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-stats.png
///
/// Payload specification:
/// Stats message payload is an XML document containing information about a request's stats when processing is complete.
///   - BytesScanned => Number of bytes that have been processed before being uncompressed (if the file is compressed).
///   - BytesProcessed => Number of bytes that have been processed after being uncompressed (if the file is compressed).
///   - BytesReturned => Total number of bytes of records payload data returned by S3.
///
/// For uncompressed files, BytesScanned and BytesProcessed are equal.
///
/// Example:
///
/// <?xml version="1.0" encoding="UTF-8"?>
/// <Stats>
///
///	<BytesScanned>512</BytesScanned>
///	<BytesProcessed>1024</BytesProcessed>
///	<BytesReturned>1024</BytesReturned>
///
/// </Stats>
pub(crate) fn new_stats_message(bytes_scanned: i64, bytes_processed: i64, bytes_returned: i64) -> Vec<u8> {
    let payload = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Stats><BytesScanned>{bytes_scanned}</BytesScanned><BytesProcessed>{bytes_processed}</BytesProcessed><BytesReturned>{bytes_returned}</BytesReturned></Stats>"
    )
    .into_bytes();
    gen_message(STATS_HEADER, &payload)
}

/// newErrorMessage - creates new Request Level Error Message. S3 sends this message if the request failed for any reason.
/// It contains the error code and error message for the failure. If S3 sends a RequestLevelError message,
/// it doesn't send an End message.
///
/// Header specification:
/// Request-level error messages contain three headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-error.png
///
/// Payload specification:
/// Request-level error messages have no payload.
pub(crate) fn new_error_message(error_code: &[u8], error_message: &[u8]) -> Vec<u8> {
    let mut buffer: Vec<u8> = Vec::new();

    buffer.extend_from_slice(&[13, b':', b'm', b'e', b's', b's', b'a', b'g', b'e', b'-', b't', b'y', b'p', b'e', 7, 0, 5, b'e', b'r', b'r', b'o', b'r']);

    buffer.extend_from_slice(&[14, b':', b'e', b'r', b'r', b'o', b'r', b'-', b'm', b'e', b's', b's', b'a', b'g', b'e', 7]);
    buffer.extend_from_slice(&(error_message.len() as u16).to_be_bytes());
    buffer.extend_from_slice(error_message);

    buffer.extend_from_slice(&[11, b':', b'e', b'r', b'r', b'o', b'r', b'-', b'c', b'o', b'd', b'e', 7]);
    buffer.extend_from_slice(&(error_code.len() as u16).to_be_bytes());
    buffer.extend_from_slice(error_code);

    gen_message(&buffer, &[])
}

// waits for the next tick of the progress ticker; never when there is none
pub(super) async fn next_progress_tick(ticker: &mut Option<tokio::time::Interval>) {
    match ticker.as_mut() {
        Some(tick) => {
            tick.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

/// newMessageWriter creates a message writer that writes to the HTTP
/// response writer
pub(crate) fn new_message_writer(w: Arc<PMutex<ResponseSink>>, get_progress_func: Option<Box<dyn ProgressSource>>) -> Arc<MessageWriter> {
    let (payload_tx, payload_rx) = mpsc::channel::<Option<BytesBuffer>>(1);
    let (err_tx, err_rx) = mpsc::channel::<Vec<u8>>(1);
    let writer = Arc::new(MessageWriter {
        writer: w,
        get_progress_func,
        bytes_returned: AtomicI64::new(0),

        payload_buffer: PMutex::new(vec![0u8; *BUF_LENGTH]),
        payload_buffer_index: AtomicUsize::new(0),
        payload_ch: payload_tx,

        fin_bytes_scanned: AtomicI64::new(0),
        fin_bytes_processed: AtomicI64::new(0),

        err_ch: err_tx,
        done_ch: CancellationToken::new(),
    });
    // go writer.start()
    tokio::spawn(writer.clone().start(payload_rx, err_rx));
    writer
}
