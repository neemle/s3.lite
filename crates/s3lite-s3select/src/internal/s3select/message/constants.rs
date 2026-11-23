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
use crate::internal::s3select::message::message_len::payload_len_for_msg_len;

// Refer genRecordsHeader().
pub(crate) static RECORDS_HEADER: &[u8] = b"\x0d:message-type\x07\x00\x05event\x0d:content-type\x07\x00\x18application/octet-stream\x0b:event-type\x07\x00\x07Records";

// Chosen for compatibility with AWS JAVA SDK
// It has a buffer size of 128K:
// https://github.com/aws/aws-sdk-java/blob/master/aws-java-sdk-s3/src/main/java/com/amazonaws/services/s3/internal/eventstreaming/MessageDecoder.java#L26
// but we must make sure there is always space to add 256 bytes:
// https://github.com/aws/aws-sdk-java/blob/master/aws-java-sdk-s3/src/main/java/com/amazonaws/services/s3/model/SelectObjectContentEventStream.java#L197
pub(crate) const MAX_RECORD_MESSAGE_LENGTH: usize = (128 << 10) - 256;

pub(crate) static BUF_LENGTH: LazyLock<usize> = LazyLock::new(|| payload_len_for_msg_len(MAX_RECORD_MESSAGE_LENGTH));

/// continuationMessage - S3 periodically sends this message to keep the TCP connection open.
/// These messages appear in responses at random. The client must detect the message type and process accordingly.
///
/// Header specification:
/// Continuation messages contain two headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-cont.png
///
/// Payload specification:
/// Continuation messages have no payload.
pub(crate) static CONTINUATION_MESSAGE: &[u8] = &[
    0, 0, 0, 57, // total byte-length.
    0, 0, 0, 41, // headers byte-length.
    139, 161, 157, 242, // prelude crc.
    13, b':', b'm', b'e', b's', b's', b'a', b'g', b'e', b'-', b't', b'y', b'p', b'e', 7, 0, 5, b'e', b'v', b'e', b'n', b't', // headers.
    11, b':', b'e', b'v', b'e', b'n', b't', b'-', b't', b'y', b'p', b'e', 7, 0, 4, b'C', b'o', b'n', b't', // headers.
    156, 134, 74, 13, // message crc.
];

// Refer genProgressHeader().
pub(crate) static PROGRESS_HEADER: &[u8] = b"\x0d:message-type\x07\x00\x05event\x0d:content-type\x07\x00\x08text/xml\x0b:event-type\x07\x00\x08Progress";

// Refer genStatsHeader().
pub(crate) static STATS_HEADER: &[u8] = b"\x0d:message-type\x07\x00\x05event\x0d:content-type\x07\x00\x08text/xml\x0b:event-type\x07\x00\x05Stats";

/// endMessage - indicates that the request is complete, and no more messages will be sent.
/// You should not assume that the request is complete until the client receives an End message.
///
/// Header specification:
/// End messages contain two headers, as follows:
/// https://docs.aws.amazon.com/AmazonS3/latest/API/images/s3select-frame-diagram-end.png
///
/// Payload specification:
/// End messages have no payload.
pub(crate) static END_MESSAGE: &[u8] = &[
    0, 0, 0, 56, // total byte-length.
    0, 0, 0, 40, // headers byte-length.
    193, 198, 132, 212, // prelude crc.
    13, b':', b'm', b'e', b's', b's', b'a', b'g', b'e', b'-', b't', b'y', b'p', b'e', 7, 0, 5, b'e', b'v', b'e', b'n', b't', // headers.
    11, b':', b'e', b'v', b'e', b'n', b't', b'-', b't', b'y', b'p', b'e', 7, 0, 3, b'E', b'n', b'd', // headers.
    207, 151, 211, 146, // message crc.
];
