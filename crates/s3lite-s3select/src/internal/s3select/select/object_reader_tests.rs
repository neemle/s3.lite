//! The object as the engine reads it: a seekable reader that opens a segment of the object at the offset it was moved to.
use super::*;
use crate::prelude::*;
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Segment {
    data: Cursor<Vec<u8>>,
    closes: Arc<AtomicUsize>,
    fail_to_close: bool,
}

impl Read for Segment {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.data.read(buffer)
    }
}

impl IoCloser for Segment {
    fn close(&mut self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::SeqCst);
        if self.fail_to_close { Err(anyhow!("close failed")) } else { Ok(()) }
    }
}

fn object(data: &[u8], closes: &Arc<AtomicUsize>, fail_to_close: bool) -> ObjectReadSeekCloser {
    let (bytes, closes) = (data.to_vec(), closes.clone());
    new_object_read_seek_closer(
        Box::new(move |offset: i64| {
            let segment: Box<dyn IoReadCloser + Send> = Box::new(Segment { data: Cursor::new(bytes[offset as usize..].to_vec()), closes: closes.clone(), fail_to_close });
            Ok(segment)
        }),
        data.len() as i64,
    )
}

fn rest(reader: &mut ObjectReadSeekCloser) -> Vec<u8> {
    let mut out = Vec::new();
    reader.read_to_end(&mut out).unwrap();
    out
}

#[test]
fn reading_starts_at_the_offset_the_reader_was_moved_to() {
    let closes = Arc::new(AtomicUsize::new(0));
    let mut reader = object(b"0123456789", &closes, false);
    assert_eq!(rest(&mut reader), b"0123456789");
    assert_eq!(reader.seek(SeekFrom::Start(4)).unwrap(), 4);
    assert_eq!(rest(&mut reader), b"456789");
    assert_eq!(reader.seek(SeekFrom::Current(2)).unwrap(), 6);
    assert_eq!(rest(&mut reader), b"6789");
    assert_eq!(reader.seek(SeekFrom::End(-3)).unwrap(), 7);
    assert_eq!(rest(&mut reader), b"789");
    // every move left the segment it was reading
    assert_eq!(closes.load(Ordering::SeqCst), 3);
}

#[test]
fn a_move_outside_the_object_is_refused() {
    let mut reader = object(b"0123456789", &Arc::new(AtomicUsize::new(0)), false);
    assert_eq!(reader.seek(SeekFrom::Current(-1)).unwrap_err().to_string(), "seek to invalid negative offset");
    assert_eq!(reader.seek(SeekFrom::End(-11)).unwrap_err().to_string(), "seek to invalid negative offset");
    assert_eq!(reader.seek(SeekFrom::Start(10)).unwrap_err().to_string(), "seek past end of object");
    assert_eq!(reader.seek(SeekFrom::End(0)).unwrap_err().to_string(), "seek past end of object");
}

#[test]
fn closing_closes_the_open_segment_once() {
    let closes = Arc::new(AtomicUsize::new(0));
    let mut reader = object(b"abc", &closes, false);
    assert_eq!(rest(&mut reader), b"abc");
    reader.close().unwrap();
    reader.close().unwrap();
    assert_eq!(closes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_segment_that_fails_to_close_makes_every_close_fail() {
    let closes = Arc::new(AtomicUsize::new(0));
    let mut reader = object(b"abc", &closes, true);
    assert_eq!(rest(&mut reader), b"abc");
    assert_eq!(reader.close().unwrap_err().to_string(), "close failed");
    assert_eq!(reader.close().unwrap_err().to_string(), "close failed");
    assert_eq!(closes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_segment_that_cannot_be_opened_is_an_error_of_the_read() {
    let mut reader = new_object_read_seek_closer(Box::new(|_| Err(anyhow!("the object is gone"))), 10);
    let error = reader.read(&mut [0u8; 4]).unwrap_err();
    assert_eq!(error.to_string(), "the object is gone");
    assert_eq!(error.kind(), std::io::ErrorKind::Other);
}

#[test]
fn closing_a_reader_that_was_never_read_closes_nothing() {
    let closes = Arc::new(AtomicUsize::new(0));
    let mut reader = object(b"abc", &closes, false);
    reader.close().unwrap();
    reader.close().unwrap();
    assert_eq!(closes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_progress_of_a_run_is_the_bytes_scanned_and_processed() {
    let request = concat!(
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType>",
        "<InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization>",
        "<RequestProgress><Enabled>TRUE</Enabled></RequestProgress></SelectObjectContentRequest>"
    );
    let parsed = new_s3_select(&mut Cursor::new(request.as_bytes().to_vec())).unwrap();
    let closes = Arc::new(AtomicUsize::new(0));
    let mut select = parsed.open(Box::new(object(b"a,b\n1,2\n", &closes, false))).unwrap();
    let source = select.progress_func().expect("progress was asked for");
    let sink: crate::internal::ResponseSink = Box::new(std::io::sink());
    select.evaluate(Arc::new(parking_lot::Mutex::new(sink))).await.unwrap();
    let (scanned, processed) = source.bytes();
    assert_eq!((scanned, processed), select.get_progress());
    assert!(scanned > 0 && processed > 0, "{scanned} {processed}");
}
