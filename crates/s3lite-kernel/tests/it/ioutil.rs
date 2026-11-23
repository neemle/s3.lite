use anyhow::anyhow;
use s3lite_kernel::internal::ioutil::{
    DEADLINE_WORK_PANICS, DISCARD, HardLimitError, IoReadCloser, IoWriter, LARGE_BLOCK,
    MAX_DEADLINE_WORK_PANIC_STACKS, MEDIUM_BLOCK, O_DIRECT_POOL_LARGE, O_DIRECT_POOL_MEDIUM,
    O_DIRECT_POOL_SMALL, SMALL_BLOCK, SyncWaitGroup, WriterOnly, append_file, copy, copy_aligned,
    copy_with_alignment, discard, discard_reader, hard_limit_reader, io_copy_buffer, io_pipe,
    io_read_full, new_aligned_byte_pool, new_deadline_worker, new_deadline_writer, new_skip_reader,
    os_mode, os_open_file, os_same_file, read_file, read_file_with_file_info, safe_close,
    same_file, wait_pipe, with_deadline,
};
use s3lite_rt::io::IoCloser;
use base64::Engine as _;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A writer that records everything, can be closed and can be told to fail.
#[derive(Clone, Default)]
struct Rec {
    data: Arc<parking_lot::Mutex<Vec<u8>>>,
    writes: Arc<AtomicUsize>,
    closed: Arc<AtomicBool>,
    fail_close: bool,
    fail_write: bool,
}

impl Rec {
    fn bytes(&self) -> Vec<u8> {
        self.data.lock().clone()
    }
}

impl Write for Rec {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail_write {
            return Err(std::io::Error::other("disk full"));
        }
        self.data.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for Rec {}

impl IoCloser for Rec {
    fn close(&mut self) -> anyhow::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        if self.fail_close {
            Err(anyhow!("close failed"))
        } else {
            Ok(())
        }
    }
}

// ---- small std replacements ----

#[test]
fn io_read_full_reports_eof_and_unexpected_eof() {
    let mut buffer = [0u8; 4];
    let (n, entry) = io_read_full(&mut Cursor::new(b"abcdef".to_vec()), &mut buffer);
    assert_eq!((n, entry.is_none(), &buffer), (4, true, b"abcd"));
    let (n, entry) = io_read_full(&mut Cursor::new(b"ab".to_vec()), &mut buffer);
    assert_eq!(n, 2);
    let entry = entry.unwrap();
    assert_eq!((entry.kind(), entry.to_string()), (std::io::ErrorKind::UnexpectedEof, "unexpected EOF".to_string()));
    let (n, entry) = io_read_full(&mut Cursor::new(Vec::new()), &mut buffer);
    assert_eq!(n, 0);
    assert_eq!(entry.unwrap().to_string(), "EOF");
    let (n, entry) = io_read_full(&mut Cursor::new(Vec::new()), &mut []);
    assert_eq!((n, entry.is_none()), (0, true));
}

struct Flaky {
    script: Vec<std::io::Result<usize>>,
}
impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.script.remove(0) {
            Ok(n) => {
                buffer[..n].fill(b'x');
                Ok(n)
            }
            Err(error) => Err(error),
        }
    }
}

#[test]
fn io_read_full_and_copy_buffer_retry_interrupted_reads_and_stop_on_errors() {
    use std::io::ErrorKind::*;
    let mut flaky = Flaky { script: vec![Err(Interrupted.into()), Ok(2), Err(Interrupted.into()), Ok(2)] };
    let mut buffer = [0u8; 4];
    assert_eq!(io_read_full(&mut flaky, &mut buffer).0, 4);
    let mut flaky = Flaky { script: vec![Ok(1), Err(std::io::Error::other("boom"))] };
    let (n, entry) = io_read_full(&mut flaky, &mut buffer);
    assert_eq!((n, entry.unwrap().to_string()), (1, "boom".to_string()));

    let rec = Rec::default();
    let mut destination = rec.clone();
    let mut source = Flaky { script: vec![Err(Interrupted.into()), Ok(3), Ok(0)] };
    assert_eq!(io_copy_buffer(&mut destination, &mut source, &mut [0u8; 8]).unwrap(), 3);
    assert_eq!(rec.bytes(), b"xxx");
    let mut source = Flaky { script: vec![Err(std::io::Error::other("read boom"))] };
    assert_eq!(io_copy_buffer(&mut destination, &mut source, &mut [0u8; 8]).unwrap_err().to_string(), "read boom");
    let mut failing = Rec { fail_write: true, ..Default::default() };
    let mut source = Cursor::new(b"abc".to_vec());
    assert_eq!(io_copy_buffer(&mut failing, &mut source, &mut [0u8; 8]).unwrap_err().to_string(), "disk full");
}

#[test]
fn copy_streams_everything_through_the_pooled_buffer() {
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    let mut out = Vec::new();
    assert_eq!(copy(&mut out, &mut Cursor::new(data.clone())).unwrap(), data.len() as i64);
    assert!(out == data);
    assert_eq!(copy(&mut Vec::new(), &mut Cursor::new(Vec::new())).unwrap(), 0);
    let mut failing = Rec { fail_write: true, ..Default::default() };
    assert!(copy(&mut failing, &mut Cursor::new(b"abc".to_vec())).is_err());
}

#[test]
fn discard_swallows_writes_and_drains_readers() {
    assert_eq!(DISCARD.write_from(b"12345").unwrap(), 5);
    let mut discard = DISCARD;
    assert_eq!(discard.write(b"xyz").unwrap(), 3);
    discard.flush().unwrap();
    let mut source = Cursor::new(vec![1u8; 100_000]);
    discard_reader(&mut source);
    assert_eq!(source.position(), 100_000, "the reader was drained");
    let _: &dyn IoWriter = &discard;
}

// ---- aligned pools ----

#[test]
fn aligned_pool_hands_out_blocks_of_its_size_and_ignores_foreign_ones() {
    let aligned_byte_pool = new_aligned_byte_pool(4096);
    assert_eq!(aligned_byte_pool.size, 4096);
    let value = aligned_byte_pool.get_value();
    assert_eq!(value.len(), 4096);
    assert_eq!(value.as_ptr() as usize % 4096, 0, "O_DIRECT alignment");
    let ptr = value.as_ptr();
    aligned_byte_pool.put(value);
    assert_eq!(aligned_byte_pool.get_value().as_ptr(), ptr, "the put block is reused");
    // a block of another size is not accepted
    assert!(aligned_byte_pool.pool.items.lock().is_empty());
    aligned_byte_pool.put(Box::new(s3lite_sysio::disk::aligned_block(8192)));
    assert!(aligned_byte_pool.pool.items.lock().is_empty(), "a foreign block is dropped, not pooled");
    aligned_byte_pool.put(Box::new(s3lite_sysio::disk::aligned_block(4096)));
    assert_eq!(aligned_byte_pool.pool.items.lock().len(), 1);
    assert_eq!((SMALL_BLOCK, MEDIUM_BLOCK, LARGE_BLOCK), (32 * 1024, 128 * 1024, 1024 * 1024));
    assert_eq!(O_DIRECT_POOL_SMALL.get_value().len(), SMALL_BLOCK);
    assert_eq!(O_DIRECT_POOL_MEDIUM.get_value().len(), MEDIUM_BLOCK);
    assert_eq!(O_DIRECT_POOL_LARGE.get_value().len(), LARGE_BLOCK);
}

// ---- writers ----

// ---- readers ----

#[test]
fn hard_limit_reader_errors_when_the_source_has_more() {
    let mut test_hard_limit_reader = hard_limit_reader(Box::new(Cursor::new(b"0123456789".to_vec())), 4);
    let mut buffer = [0u8; 4];
    assert_eq!(test_hard_limit_reader.read(&mut buffer).unwrap(), 4);
    let error = test_hard_limit_reader.read(&mut buffer).unwrap_err();
    assert_eq!(error.to_string(), "input provided more bytes than specified");
    // the error is sticky
    assert!(test_hard_limit_reader.read(&mut buffer).is_err());
    // exactly n bytes then EOF is fine
    let mut test_hard_limit_reader = hard_limit_reader(Box::new(Cursor::new(b"abcd".to_vec())), 4);
    let mut all = Vec::new();
    test_hard_limit_reader.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"abcd");
    // source errors pass through
    let mut test_hard_limit_reader = hard_limit_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("src")) ] }), 4);
    assert_eq!(test_hard_limit_reader.read(&mut buffer).unwrap_err().to_string(), "src");
    assert_eq!(HardLimitError::Overread.to_string(), "input provided more bytes than specified");
}

#[test]
fn skip_reader_skips_the_prefix() {
    let data: Vec<u8> = (0..100u8).collect();
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(data.clone())), 10);
    let mut buffer = [0u8; 20];
    assert_eq!(skip_reader.read(&mut buffer).unwrap(), 20);
    assert_eq!(&buffer[..], &data[10..30]);
    let mut rest = Vec::new();
    skip_reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, &data[30..]);
}

#[test]
fn skip_reader_small_reads_with_a_large_skip_use_the_pooled_buffer() {
    let data: Vec<u8> = (0..200u8).collect();
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(data.clone())), 150);
    let mut buffer = [0u8; 8];
    assert_eq!(skip_reader.read(&mut buffer).unwrap(), 8);
    assert_eq!(&buffer[..], &data[150..158]);
    // an empty read never consumes
    assert_eq!(skip_reader.read(&mut []).unwrap(), 0);
}

#[test]
fn skip_reader_reports_eof_and_errors_while_skipping() {
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(vec![1u8; 5])), 10);
    assert_eq!(skip_reader.read(&mut [0u8; 4]).unwrap(), 0, "source ended inside the skipped region");
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(vec![1u8; 5])), 10);
    assert_eq!(skip_reader.read(&mut [0u8; 64 * 1024]).unwrap(), 0);
    let mut skip_reader = new_skip_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("skip failed"))] }), 3);
    assert_eq!(skip_reader.read(&mut [0u8; 8]).unwrap_err().to_string(), "skip failed");
    let mut skip_reader = new_skip_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("small skip failed"))] }), 100);
    assert_eq!(skip_reader.read(&mut [0u8; 8]).unwrap_err().to_string(), "small skip failed");
}

// ---- files ----

#[test]
fn read_file_and_open_helpers() {
    let directory = tempdir("ioutil_read");
    let f = directory.join("a.txt");
    std::fs::write(&f, b"hello world").unwrap();
    let path = f.to_str().unwrap();
    assert_eq!(read_file(path).unwrap(), b"hello world");
    let (data, metadata) = read_file_with_file_info(path).unwrap();
    assert_eq!(data, b"hello world");
    assert_eq!(metadata.len(), 11);
    assert!(read_file(directory.join("missing").to_str().unwrap()).is_err());
    assert!(read_file_with_file_info(directory.join("missing").to_str().unwrap()).is_err());
    std::fs::write(directory.join("empty"), b"").unwrap();
    assert!(read_file(directory.join("empty").to_str().unwrap()).unwrap().is_empty());
    // flags: write-only create, then read-write
    let w = os_open_file(directory.join("w.txt").to_str().unwrap(), libc::O_WRONLY | libc::O_CREAT, 0o644).unwrap();
    (&w).write_all(b"data").unwrap();
    assert_eq!(std::fs::read(directory.join("w.txt")).unwrap(), b"data");
    assert!(os_open_file(directory.join("nope.txt").to_str().unwrap(), libc::O_RDONLY, 0o644).is_err());
    let mut rw = os_open_file(path, libc::O_RDWR, 0o644).unwrap();
    let mut first = [0u8; 5];
    rw.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"hello");
    // reading a directory fails at read_exact
    assert!(read_file(directory.to_str().unwrap()).is_err());
    assert!(read_file_with_file_info(directory.to_str().unwrap()).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn append_file_appends_and_creates() {
    let directory = tempdir("ioutil_append");
    let (test_directory, other_directory) = (directory.join("a"), directory.join("b"));
    std::fs::write(&test_directory, b"one").unwrap();
    std::fs::write(&other_directory, b"two").unwrap();
    append_file(test_directory.to_str().unwrap(), other_directory.to_str().unwrap(), false).unwrap();
    assert_eq!(std::fs::read(&test_directory).unwrap(), b"onetwo");
    append_file(test_directory.to_str().unwrap(), other_directory.to_str().unwrap(), true).unwrap();
    assert_eq!(std::fs::read(&test_directory).unwrap(), b"onetwotwo");
    let created = directory.join("new");
    append_file(created.to_str().unwrap(), other_directory.to_str().unwrap(), false).unwrap();
    assert_eq!(std::fs::read(&created).unwrap(), b"two");
    assert!(append_file(test_directory.to_str().unwrap(), directory.join("missing").to_str().unwrap(), false).is_err());
    assert!(append_file(directory.join("no_such_dir/x").to_str().unwrap(), other_directory.to_str().unwrap(), false).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn same_file_compares_identity_mtime_mode_and_size() {
    let directory = tempdir("ioutil_samefile");
    let (test_directory, other_directory) = (directory.join("a"), directory.join("b"));
    std::fs::write(&test_directory, b"x").unwrap();
    std::fs::write(&other_directory, b"x").unwrap();
    let (ma, mb) = (std::fs::metadata(&test_directory).unwrap(), std::fs::metadata(&other_directory).unwrap());
    assert!(same_file(&ma, &std::fs::metadata(&test_directory).unwrap()));
    assert!(os_same_file(&ma, &ma));
    assert!(!os_same_file(&ma, &mb), "different inode");
    assert!(!same_file(&ma, &mb));
    assert_eq!(os_mode(&ma), os_mode(&mb));
    // same file, changed contents/mtime/mode
    let before = std::fs::metadata(&test_directory).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&test_directory, b"xy").unwrap();
    assert!(!same_file(&before, &std::fs::metadata(&test_directory).unwrap()));
    use std::os::unix::fs::PermissionsExt;
    let before = std::fs::metadata(&test_directory).unwrap();
    std::fs::set_permissions(&test_directory, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!same_file(&before, &std::fs::metadata(&test_directory).unwrap()), "mode (and ctime-independent mtime) changed");
    std::fs::remove_dir_all(&directory).unwrap();
}

fn tempdir(tag: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!("s3lite_kernel_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&test_temp_dir);
    std::fs::create_dir_all(&test_temp_dir).unwrap();
    test_temp_dir
}

#[test]
fn copy_aligned_streams_unaligned_totals() {
    let directory = tempdir("ioutil_aligned");
    let file = std::fs::File::create(directory.join("sink")).unwrap();
    let data: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let mut out = Vec::new();
    let mut buffer = vec![0u8; 4096];
    let n = copy_aligned(&mut out, &mut Cursor::new(data.clone()), &mut buffer, data.len() as i64, &file).unwrap();
    assert_eq!(n, 10_000);
    assert!(out == data);
    // zero total is a no-op
    assert_eq!(copy_aligned(&mut Vec::new(), &mut Cursor::new(vec![1u8]), &mut buffer, 0, &file).unwrap(), 0);
    // exactly aligned
    let aligned = vec![7u8; 8192];
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(aligned.clone()), &mut buffer, 8192, &file).unwrap(), 8192);
    assert_eq!(out, aligned);
    // unknown size (total < 0) copies until EOF
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(data.clone()), &mut buffer, -1, &file).unwrap(), 10_000);
    assert!(out == data);
    // the source ends before the announced size
    let mut out = Vec::new();
    let error = copy_aligned(&mut out, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "unexpected EOF");
    // a source error is returned as is
    let error = copy_aligned(&mut Vec::new(), &mut Flaky { script: vec![Err(std::io::Error::other("src down"))] }, &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "src down");
    std::fs::remove_dir_all(&directory).unwrap();
}

/// Accepts at most `cap` bytes per write call.
struct Short {
    cap: usize,
    err_on: Option<usize>,
    calls: usize,
}
impl Write for Short {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if Some(self.calls) == self.err_on {
            return Err(std::io::Error::other("sink error"));
        }
        Ok(bytes.len().min(self.cap))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn copy_aligned_reports_short_and_failed_writes() {
    let directory = tempdir("ioutil_aligned_err");
    let file = std::fs::File::create(directory.join("sink")).unwrap();
    let mut buffer = vec![0u8; 4096];
    let data = vec![1u8; 4096];
    // aligned write that is short
    let error = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(data.clone()), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(error.to_string(), "short write");
    // aligned write that fails
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(data), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // a buffer larger than one block: the aligned part and the unaligned tail are written separately
    let mut wide = vec![0u8; 8192];
    let big = vec![1u8; 5000];
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error", "aligned part fails");
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error", "tail fails");
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap(), 5000);
    assert_eq!(out, big);
    // a 4096-byte buffer: the second block is the unaligned tail
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // unaligned tail only (shorter than one block): the tail write fails
    let error = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "sink error");
    // short tail write
    let error = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(error.to_string(), "short write");
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn safe_close_drops_the_sender() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<u8>(1);
    safe_close(Some(sender));
    assert!(receiver.try_recv().is_err());
    assert!(matches!(receiver.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
    // closing "nil" only prints a stack, it must not panic
    safe_close::<u8>(None);
}

// ---- pipes ----

#[test]
fn io_pipe_is_synchronous_and_reports_eof_and_errors() {
    let (value, w) = io_pipe();
    let writer = std::thread::spawn(move || {
        assert_eq!(w.write_from(b"hello").unwrap(), 5);
        assert_eq!(w.write_from(b"").unwrap(), 0);
        w.close().unwrap();
        w
    });
    let mut got = Vec::new();
    let mut buffer = [0u8; 3];
    loop {
        let n = value.read_into(&mut buffer).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(got, b"hello");
    let w = writer.join().unwrap();
    // writing after the writer closed fails
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "io: read/write on closed pipe");
    assert_eq!(value.read_into(&mut buffer).unwrap(), 0, "still EOF");
}

#[test]
fn io_pipe_writer_close_with_error_surfaces_to_the_reader() {
    let (value, w) = io_pipe();
    w.close_with_error(Some(anyhow!("upstream failed"))).unwrap();
    w.close_with_error(Some(anyhow!("ignored second error"))).unwrap();
    let error = value.read_into(&mut [0u8; 4]).unwrap_err();
    assert_eq!(error.to_string(), "upstream failed");
}

#[test]
fn io_pipe_reader_close_breaks_the_writer() {
    let (value, w) = io_pipe();
    value.close().unwrap();
    let error = w.write_from(b"data").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "io: read/write on closed pipe");
    assert_eq!(value.read_into(&mut [0u8; 1]).unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    let (value, w) = io_pipe();
    value.close_with_error(Some(anyhow!("reader gone"))).unwrap();
    value.close_with_error(Some(anyhow!("second"))).unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "reader gone");
}

#[test]
fn io_pipe_reader_closing_unblocks_a_pending_writer() {
    let (value, w) = io_pipe();
    let writer = std::thread::spawn(move || w.write_from(b"blocked until read or closed"));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!writer.is_finished());
    value.close_with_error(Some(anyhow!("stop"))).unwrap();
    assert_eq!(writer.join().unwrap().unwrap_err().to_string(), "stop");
}

#[test]
fn io_pipe_second_write_waits_for_the_first_to_be_consumed() {
    let (value, w) = io_pipe();
    let w = Arc::new(w);
    let w1 = w.clone();
    let first = std::thread::spawn(move || w1.write_from(b"first"));
    std::thread::sleep(Duration::from_millis(40));
    let w2 = w;
    let second = std::thread::spawn(move || w2.write_from(b"second"));
    std::thread::sleep(Duration::from_millis(40));
    let mut buffer = [0u8; 16];
    let mut got = Vec::new();
    while got.len() < 11 {
        let n = value.read_into(&mut buffer).unwrap();
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(first.join().unwrap().unwrap(), 5);
    assert_eq!(second.join().unwrap().unwrap(), 6);
    assert_eq!(got.len(), 11);
    // io::Read / io::Write adapters
    let (mut value, w) = io_pipe();
    std::thread::spawn(move || {
        let mut w = w;
        w.write_all(b"via trait").unwrap();
        w.flush().unwrap();
    });
    let mut items = [0u8; 9];
    value.read_exact(&mut items).unwrap();
    assert_eq!(&items, b"via trait");
}

#[test]
fn wait_pipe_blocks_the_reader_close_until_the_writer_closed() {
    let (value, mut w) = wait_pipe();
    let reader = std::thread::spawn(move || {
        let mut value = value;
        let mut all = Vec::new();
        value.read_to_end(&mut all).unwrap();
        // CloseWithError waits for the writer side to finish
        value.close_with_error(None).unwrap();
        all
    });
    w.write_all(b"payload").unwrap();
    w.flush().unwrap();
    w.close_with_error(None).unwrap();
    w.close_with_error(None).unwrap(); // idempotent: `done` runs once
    assert_eq!(reader.join().unwrap(), b"payload");
}

#[test]
fn wait_pipe_reader_close_waits_for_the_writer() {
    let (value, w) = wait_pipe();
    let closer = std::thread::spawn(move || value.close_with_error(Some(anyhow!("reader done"))));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!closer.is_finished(), "waits for the writer side");
    // the writer notices the closed reader and releases the wait group
    assert!(w.write_from(b"x").is_err());
    w.close_with_error(None).unwrap();
    closer.join().unwrap().unwrap();
}

#[test]
fn sync_wait_group_stand_in() {
    let wg = SyncWaitGroup::default();
    wg.add_entry(2);
    let w = wg.clone();
    let waiter = std::thread::spawn(move || w.wait());
    std::thread::sleep(Duration::from_millis(30));
    assert!(!waiter.is_finished());
    wg.done();
    wg.done();
    waiter.join().unwrap();
    wg.wait(); // already zero
}

// ---- deadlines ----

// The tests run `WithDeadline` through one closure/future type, so every branch of the generic function is covered by a
// single instantiation.
type WorkFn = Box<dyn FnOnce(CancellationToken) -> futures::future::BoxFuture<'static, anyhow::Result<u8>> + Send>;

fn work<Fut>(f: impl FnOnce(CancellationToken) -> Fut + Send + 'static) -> WorkFn
where
    Fut: std::future::Future<Output = anyhow::Result<u8>> + Send + 'static,
{
    Box::new(move |item| Box::pin(f(item)))
}

async fn wd(ctx: CancellationToken, timeout: Duration, f: WorkFn) -> anyhow::Result<u8> {
    with_deadline(ctx, timeout, f).await
}

#[tokio::test]
async fn with_deadline_returns_the_value_the_error_or_the_timeout() {
    let value = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(42) })).await.unwrap();
    assert_eq!(value, 42);
    let entry = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Err(anyhow!("work failed")) })).await.unwrap_err();
    assert_eq!(entry.to_string(), "work failed");
    let entry = wd(
        CancellationToken::new(),
        Duration::from_millis(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context deadline exceeded");
}

#[tokio::test]
async fn with_deadline_cancels_the_work_token_after_returning() {
    let seen = Arc::new(parking_lot::Mutex::new(None::<CancellationToken>));
    let test_seen = seen.clone();
    let entry = wd(
        CancellationToken::new(),
        Duration::from_millis(20),
        work(move |ctx| {
            *test_seen.lock() = Some(ctx);
            async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(1)
            }
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context deadline exceeded");
    assert!(seen.lock().as_ref().unwrap().is_cancelled(), "the work function is told to stop");
}

#[tokio::test]
async fn with_deadline_honors_the_parent_cancellation() {
    let parent = CancellationToken::new();
    let test_parent = parent.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        test_parent.cancel();
    });
    let entry = wd(
        parent,
        Duration::from_secs(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context canceled");
}

#[tokio::test]
async fn a_panic_inside_the_deadline_work_becomes_an_error() {
    let before = DEADLINE_WORK_PANICS.load(Ordering::SeqCst);
    let panics: Vec<(WorkFn, &str)> = vec![
        (work(|_| async { panic!("work exploded") }), "panic in deadline-bounded work: work exploded"),
        (work(|_| async { panic!("{}", format!("formatted {}", 7)) }), "panic in deadline-bounded work: formatted 7"),
        (work(|_| async { std::panic::panic_any(5u32) }), "panic in deadline-bounded work: unknown panic"),
    ];
    for (f, want) in panics {
        let error = wd(CancellationToken::new(), Duration::from_secs(5), f).await.unwrap_err();
        assert_eq!(error.to_string(), want);
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) >= before + 3);
    // the runtime and later calls are unaffected
    assert_eq!(wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(1) })).await.unwrap(), 1);
}

#[tokio::test]
async fn panic_stack_dumps_are_capped_but_errors_keep_coming() {
    for _ in 0..(MAX_DEADLINE_WORK_PANIC_STACKS + 3) {
        let error = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { panic!("again") })).await.unwrap_err();
        assert_eq!(error.to_string(), "panic in deadline-bounded work: again");
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) > MAX_DEADLINE_WORK_PANIC_STACKS);
}

#[tokio::test]
async fn deadline_worker_runs_blocking_closures() {
    let w = new_deadline_worker(Duration::from_secs(5));
    w.run(|| Ok(())).await.unwrap();
    assert_eq!(w.run(|| Err(anyhow!("job failed"))).await.unwrap_err().to_string(), "job failed");
    let slow = new_deadline_worker(Duration::from_millis(20));
    let run = slow.run(|| Ok(())).await;
    assert!(run.is_ok(), "an immediate closure finishes inside the deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadline_writer_enforces_per_write_deadlines_and_remembers_failures() {
    let rec = Rec::default();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: rec.clone(), delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"abc").await.unwrap(), 3);
    assert_eq!(rec.bytes(), b"abc");
    w.close().unwrap();
    assert!(rec.closed.load(Ordering::SeqCst));
    assert_eq!(w.write_from(b"more").await.unwrap_err().to_string(), "we are closed", "no reuse after Close");

    // a write that takes longer than the deadline
    let slow = Rec::default();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: slow.clone(), delay: Duration::from_millis(300) }), Duration::from_millis(40));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "context deadline exceeded");
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), "context deadline exceeded", "the error is sticky");

    // a failing sink and a failing close
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_write: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "disk full");
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_close: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.close().unwrap_err().to_string(), "close failed");
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "close failed", "the close error is remembered");
}

struct DwSink {
    rec: Rec,
    delay: Duration,
}
impl Write for DwSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.delay);
        self.rec.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl IoWriter for DwSink {}
impl IoCloser for DwSink {
    fn close(&mut self) -> anyhow::Result<()> {
        self.rec.close()
    }
}

#[test]
fn io_closer_blanket_impls_cover_read_closers() {
    struct R(Cursor<Vec<u8>>, bool);
    impl Read for R {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(bytes)
        }
    }
    impl IoCloser for R {
        fn close(&mut self) -> anyhow::Result<()> {
            self.1 = true;
            Ok(())
        }
    }
    let mut io_read_closer: Box<dyn IoReadCloser> = Box::new(R(Cursor::new(b"ab".to_vec()), false));
    let mut text = String::new();
    io_read_closer.read_to_string(&mut text).unwrap();
    io_read_closer.close().unwrap();
    assert_eq!(text, "ab");
}

#[test]
fn writer_only_forwards_write_and_flush() {
    let mut sink = Vec::new();
    {
        let mut w = WriterOnly { writer: &mut sink };
        w.write_all(b"abc").unwrap();
        w.flush().unwrap();
    }
    assert_eq!(sink, b"abc");
}

#[test]
fn wait_pipe_reader_derefs_to_the_plain_pipe_reader() {
    let (value, w) = wait_pipe();
    // Close is the io_PipeReader method reached through Deref: it does not wait for the writer
    value.close().unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    w.close_with_error(None).unwrap();
}

#[test]
fn skip_reader_with_a_large_read_buffer_skips_in_chunks() {
    let data: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(data.clone())), 100_000);
    let mut buffer = vec![0u8; 40_000];
    let n = skip_reader.read(&mut buffer).unwrap();
    assert_eq!(&buffer[..n], &data[100_000..100_000 + n]);
}

#[test]
fn append_file_reports_a_source_that_cannot_be_read() {
    let directory = tempdir("ioutil_append_dir");
    let destination = directory.join("dst");
    // a directory opens fine but reading it fails inside the copy
    assert!(append_file(destination.to_str().unwrap(), directory.to_str().unwrap(), false).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_writer_is_reported_by_the_deadline_writer_and_does_not_poison_it() {
    struct Bomb;
    impl Write for Bomb {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            panic!("sink exploded");
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl IoWriter for Bomb {}
    impl IoCloser for Bomb {
        fn close(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
    }
    let mut w = new_deadline_writer(Box::new(Bomb), Duration::from_secs(5));
    let error = w.write_from(b"x").await.unwrap_err().to_string();
    assert!(error.contains("panic"), "{error}");
    // the failure is remembered, later writes fail fast with the same error
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), error);
}

#[test]
fn copy_with_alignment_reports_a_failing_direct_io_switch_and_skips_it_for_aligned_data() {
    let mut buffer = vec![0u8; 4096];
    let error = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &mut || Err(anyhow!("fcntl failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fcntl failed");
    let mut calls = 0;
    let written = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 4096]), &mut buffer, 4096, &mut || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!((written, calls), (4096, 0), "an aligned block is written with O_DIRECT still on");
}
