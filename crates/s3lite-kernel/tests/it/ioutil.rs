use anyhow::anyhow;
use s3lite_kernel::internal::ioutil::*;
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
    closable: bool,
}

impl Rec {
    fn closable() -> Rec {
        Rec { closable: true, ..Default::default() }
    }
    fn bytes(&self) -> Vec<u8> {
        self.data.lock().clone()
    }
}

impl Write for Rec {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail_write {
            return Err(std::io::Error::other("disk full"));
        }
        self.data.lock().extend_from_slice(p);
        Ok(p.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for Rec {
    fn as_closer(&mut self) -> Option<&mut dyn IoCloser> {
        if self.closable {
            Some(self)
        } else {
            None
        }
    }
}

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
    let (n, e) = io_read_full(&mut Cursor::new(b"abcdef".to_vec()), &mut buffer);
    assert_eq!((n, e.is_none(), &buffer), (4, true, b"abcd"));
    let (n, e) = io_read_full(&mut Cursor::new(b"ab".to_vec()), &mut buffer);
    assert_eq!(n, 2);
    let e = e.unwrap();
    assert_eq!((e.kind(), e.to_string()), (std::io::ErrorKind::UnexpectedEof, "unexpected EOF".to_string()));
    let (n, e) = io_read_full(&mut Cursor::new(Vec::new()), &mut buffer);
    assert_eq!(n, 0);
    assert_eq!(e.unwrap().to_string(), "EOF");
    let (n, e) = io_read_full(&mut Cursor::new(Vec::new()), &mut []);
    assert_eq!((n, e.is_none()), (0, true));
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
            Err(e) => Err(e),
        }
    }
}

#[test]
fn io_read_full_and_copy_buffer_retry_interrupted_reads_and_stop_on_errors() {
    use std::io::ErrorKind::*;
    let mut r = Flaky { script: vec![Err(Interrupted.into()), Ok(2), Err(Interrupted.into()), Ok(2)] };
    let mut buffer = [0u8; 4];
    assert_eq!(io_read_full(&mut r, &mut buffer).0, 4);
    let mut r = Flaky { script: vec![Ok(1), Err(std::io::Error::other("boom"))] };
    let (n, e) = io_read_full(&mut r, &mut buffer);
    assert_eq!((n, e.unwrap().to_string()), (1, "boom".to_string()));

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
    let mut d = DISCARD;
    assert_eq!(d.write(b"xyz").unwrap(), 3);
    d.flush().unwrap();
    let mut source = Cursor::new(vec![1u8; 100_000]);
    discard_reader(&mut source);
    assert_eq!(source.position(), 100_000, "the reader was drained");
    let _: &dyn IoWriter = &d;
}

// ---- aligned pools ----

#[test]
fn aligned_pool_hands_out_blocks_of_its_size_and_ignores_foreign_ones() {
    let p = new_aligned_byte_pool(4096);
    assert_eq!(p.size, 4096);
    let b = p.get_value();
    assert_eq!(b.len(), 4096);
    assert_eq!(b.as_ptr() as usize % 4096, 0, "O_DIRECT alignment");
    let ptr = b.as_ptr();
    p.put(b);
    assert_eq!(p.get_value().as_ptr(), ptr, "the put block is reused");
    // a block of another size is not accepted
    assert!(p.pool.items.lock().is_empty());
    p.put(Box::new(s3lite_sysio::disk::aligned_block(8192)));
    assert!(p.pool.items.lock().is_empty(), "a foreign block is dropped, not pooled");
    p.put(Box::new(s3lite_sysio::disk::aligned_block(4096)));
    assert_eq!(p.pool.items.lock().len(), 1);
    assert_eq!((SMALL_BLOCK, MEDIUM_BLOCK, LARGE_BLOCK), (32 * 1024, 128 * 1024, 1024 * 1024));
    assert_eq!(O_DIRECT_POOL_SMALL.get_value().len(), SMALL_BLOCK);
    assert_eq!(O_DIRECT_POOL_MEDIUM.get_value().len(), MEDIUM_BLOCK);
    assert_eq!(O_DIRECT_POOL_LARGE.get_value().len(), LARGE_BLOCK);
}

// ---- writers ----

#[test]
fn write_on_closer_writes_once_on_close_when_nothing_was_written() {
    let rec = Rec::closable();
    let mut w = write_on_close(Box::new(rec.clone()));
    assert!(!w.has_written());
    w.close().unwrap();
    assert!(w.has_written());
    assert_eq!(rec.writes.load(Ordering::SeqCst), 1, "one empty write so HTTP headers go out");
    assert!(rec.closed.load(Ordering::SeqCst));
    assert!(rec.bytes().is_empty());
}

#[test]
fn write_on_closer_does_not_add_a_write_after_data() {
    let rec = Rec::closable();
    let mut w = write_on_close(Box::new(rec.clone()));
    w.write_all(b"data").unwrap();
    w.flush().unwrap();
    assert!(w.has_written());
    IoCloser::close(&mut w).unwrap();
    assert_eq!(rec.writes.load(Ordering::SeqCst), 1);
    assert_eq!(rec.bytes(), b"data");
    // writer without Close support: Close is Ok
    let mut plain = write_on_close(Box::new(Rec::default()));
    plain.close().unwrap();
    // close errors propagate, and a failing first write aborts Close
    let mut bad_close = write_on_close(Box::new(Rec { fail_close: true, closable: true, ..Default::default() }));
    assert_eq!(bad_close.close().unwrap_err().to_string(), "close failed");
    let mut bad_write = write_on_close(Box::new(Rec { fail_write: true, closable: true, ..Default::default() }));
    assert_eq!(bad_write.close().unwrap_err().to_string(), "disk full");
    let _: &dyn IoWriter = &w;
}

#[test]
fn limit_writer_skips_then_limits() {
    let rec = Rec::closable();
    let mut w = limited_writer(Box::new(rec.clone()), 3, 4);
    assert_eq!(w.write(b"ab").unwrap(), 2, "entirely skipped");
    assert_eq!(w.write(b"cdefg").unwrap(), 5, "reports the full length even when truncated");
    assert_eq!(rec.bytes(), b"defg");
    assert_eq!(w.write(b"more").unwrap(), 4, "limit reached: swallowed");
    assert_eq!(rec.bytes(), b"defg");
    w.flush().unwrap();
    IoCloser::close(&mut w).unwrap();
    assert!(rec.closed.load(Ordering::SeqCst));
    let _: &dyn IoWriter = &w;
}

#[test]
fn limit_writer_partial_limit_and_error_paths() {
    let rec = Rec::default();
    let mut w = limited_writer(Box::new(rec.clone()), 0, 3);
    assert_eq!(w.write(b"abcdef").unwrap(), 6);
    assert_eq!(rec.bytes(), b"abc");
    assert_eq!(w.write(b"x").unwrap(), 1);
    assert_eq!(rec.bytes(), b"abc");
    assert!(w.close().is_ok(), "closing a writer without Close support is fine");
    // within-limit write that fails at the sink
    let mut f = limited_writer(Box::new(Rec { fail_write: true, ..Default::default() }), 0, 10);
    assert_eq!(f.write(b"abc").unwrap_err().to_string(), "disk full");
    // truncating write that fails at the sink
    let mut f = limited_writer(Box::new(Rec { fail_write: true, ..Default::default() }), 0, 2);
    assert_eq!(f.write(b"abc").unwrap_err().to_string(), "disk full");
    // zero limit: everything swallowed, nothing written
    let rec = Rec::default();
    let mut z = limited_writer(Box::new(rec.clone()), 0, 0);
    assert_eq!(z.write(b"abc").unwrap(), 3);
    assert!(rec.bytes().is_empty());
}

#[test]
fn nop_closer_hides_the_close_of_the_underlying_writer() {
    let rec = Rec::closable();
    let mut w = nop_closer(Box::new(rec.clone()));
    w.write_all(b"hi").unwrap();
    w.flush().unwrap();
    w.close().unwrap();
    assert!(!rec.closed.load(Ordering::SeqCst));
    assert_eq!(rec.bytes(), b"hi");
}

// ---- readers ----

#[test]
fn hard_limit_reader_errors_when_the_source_has_more() {
    let mut r = hard_limit_reader(Box::new(Cursor::new(b"0123456789".to_vec())), 4);
    let mut buffer = [0u8; 4];
    assert_eq!(r.read(&mut buffer).unwrap(), 4);
    let e = r.read(&mut buffer).unwrap_err();
    assert_eq!(e.to_string(), "input provided more bytes than specified");
    // the error is sticky
    assert!(r.read(&mut buffer).is_err());
    // exactly n bytes then EOF is fine
    let mut r = hard_limit_reader(Box::new(Cursor::new(b"abcd".to_vec())), 4);
    let mut all = Vec::new();
    r.read_to_end(&mut all).unwrap();
    assert_eq!(all, b"abcd");
    // source errors pass through
    let mut r = hard_limit_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("src")) ] }), 4);
    assert_eq!(r.read(&mut buffer).unwrap_err().to_string(), "src");
    assert_eq!(HardLimitError::Overread.to_string(), "input provided more bytes than specified");
}

#[test]
fn skip_reader_skips_the_prefix() {
    let data: Vec<u8> = (0..100u8).collect();
    let mut r = new_skip_reader(Box::new(Cursor::new(data.clone())), 10);
    let mut buffer = [0u8; 20];
    assert_eq!(r.read(&mut buffer).unwrap(), 20);
    assert_eq!(&buffer[..], &data[10..30]);
    let mut rest = Vec::new();
    r.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, &data[30..]);
}

#[test]
fn skip_reader_small_reads_with_a_large_skip_use_the_pooled_buffer() {
    let data: Vec<u8> = (0..200u8).collect();
    let mut r = new_skip_reader(Box::new(Cursor::new(data.clone())), 150);
    let mut buffer = [0u8; 8];
    assert_eq!(r.read(&mut buffer).unwrap(), 8);
    assert_eq!(&buffer[..], &data[150..158]);
    // an empty read never consumes
    assert_eq!(r.read(&mut []).unwrap(), 0);
}

#[test]
fn skip_reader_reports_eof_and_errors_while_skipping() {
    let mut r = new_skip_reader(Box::new(Cursor::new(vec![1u8; 5])), 10);
    assert_eq!(r.read(&mut [0u8; 4]).unwrap(), 0, "source ended inside the skipped region");
    let mut r = new_skip_reader(Box::new(Cursor::new(vec![1u8; 5])), 10);
    assert_eq!(r.read(&mut [0u8; 64 * 1024]).unwrap(), 0);
    let mut r = new_skip_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("skip failed"))] }), 3);
    assert_eq!(r.read(&mut [0u8; 8]).unwrap_err().to_string(), "skip failed");
    let mut r = new_skip_reader(Box::new(Flaky { script: vec![Err(std::io::Error::other("small skip failed"))] }), 100);
    assert_eq!(r.read(&mut [0u8; 8]).unwrap_err().to_string(), "small skip failed");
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
    let mut opened = os_open(path).unwrap();
    let mut s = String::new();
    opened.read_to_string(&mut s).unwrap();
    assert_eq!(s, "hello world");
    assert!(os_open(directory.join("missing").to_str().unwrap()).is_err());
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
    let (a, b) = (directory.join("a"), directory.join("b"));
    std::fs::write(&a, b"one").unwrap();
    std::fs::write(&b, b"two").unwrap();
    append_file(a.to_str().unwrap(), b.to_str().unwrap(), false).unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), b"onetwo");
    append_file(a.to_str().unwrap(), b.to_str().unwrap(), true).unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), b"onetwotwo");
    let created = directory.join("new");
    append_file(created.to_str().unwrap(), b.to_str().unwrap(), false).unwrap();
    assert_eq!(std::fs::read(&created).unwrap(), b"two");
    assert!(append_file(a.to_str().unwrap(), directory.join("missing").to_str().unwrap(), false).is_err());
    assert!(append_file(directory.join("no_such_dir/x").to_str().unwrap(), b.to_str().unwrap(), false).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn same_file_compares_identity_mtime_mode_and_size() {
    let directory = tempdir("ioutil_samefile");
    let (a, b) = (directory.join("a"), directory.join("b"));
    std::fs::write(&a, b"x").unwrap();
    std::fs::write(&b, b"x").unwrap();
    let (ma, mb) = (std::fs::metadata(&a).unwrap(), std::fs::metadata(&b).unwrap());
    assert!(same_file(&ma, &std::fs::metadata(&a).unwrap()));
    assert!(os_same_file(&ma, &ma));
    assert!(!os_same_file(&ma, &mb), "different inode");
    assert!(!same_file(&ma, &mb));
    assert_eq!(os_mode(&ma), os_mode(&mb));
    // same file, changed contents/mtime/mode
    let before = std::fs::metadata(&a).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&a, b"xy").unwrap();
    assert!(!same_file(&before, &std::fs::metadata(&a).unwrap()));
    use std::os::unix::fs::PermissionsExt;
    let before = std::fs::metadata(&a).unwrap();
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!same_file(&before, &std::fs::metadata(&a).unwrap()), "mode (and ctime-independent mtime) changed");
    std::fs::remove_dir_all(&directory).unwrap();
}

fn tempdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("s3lite_kernel_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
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
    let e = copy_aligned(&mut out, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(e.to_string(), "unexpected EOF");
    // a source error is returned as is
    let e = copy_aligned(&mut Vec::new(), &mut Flaky { script: vec![Err(std::io::Error::other("src down"))] }, &mut buffer, 100, &file).unwrap_err();
    assert_eq!(e.to_string(), "src down");
    std::fs::remove_dir_all(&directory).unwrap();
}

/// Accepts at most `cap` bytes per write call.
struct Short {
    cap: usize,
    err_on: Option<usize>,
    calls: usize,
}
impl Write for Short {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if Some(self.calls) == self.err_on {
            return Err(std::io::Error::other("sink error"));
        }
        Ok(p.len().min(self.cap))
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
    let e = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(data.clone()), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(e.to_string(), "short write");
    // aligned write that fails
    let e = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(data), &mut buffer, 4096, &file).unwrap_err();
    assert_eq!(e.to_string(), "sink error");
    // a buffer larger than one block: the aligned part and the unaligned tail are written separately
    let mut wide = vec![0u8; 8192];
    let big = vec![1u8; 5000];
    let e = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(e.to_string(), "sink error", "aligned part fails");
    let e = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap_err();
    assert_eq!(e.to_string(), "sink error", "tail fails");
    let mut out = Vec::new();
    assert_eq!(copy_aligned(&mut out, &mut Cursor::new(big.clone()), &mut wide, 5000, &file).unwrap(), 5000);
    assert_eq!(out, big);
    // a 4096-byte buffer: the second block is the unaligned tail
    let e = copy_aligned(&mut Short { cap: 4096, err_on: Some(2), calls: 0 }, &mut Cursor::new(big), &mut buffer, 5000, &file).unwrap_err();
    assert_eq!(e.to_string(), "sink error");
    // unaligned tail only (shorter than one block): the tail write fails
    let e = copy_aligned(&mut Short { cap: 4096, err_on: Some(1), calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(e.to_string(), "sink error");
    // short tail write
    let e = copy_aligned(&mut Short { cap: 10, err_on: None, calls: 0 }, &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &file).unwrap_err();
    assert_eq!(e.to_string(), "short write");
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
    let (r, w) = io_pipe();
    let writer = std::thread::spawn(move || {
        assert_eq!(w.write_from(b"hello").unwrap(), 5);
        assert_eq!(w.write_from(b"").unwrap(), 0);
        w.close().unwrap();
        w
    });
    let mut got = Vec::new();
    let mut buffer = [0u8; 3];
    loop {
        let n = r.read_into(&mut buffer).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(got, b"hello");
    let w = writer.join().unwrap();
    // writing after the writer closed fails
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "io: read/write on closed pipe");
    assert_eq!(r.read_into(&mut buffer).unwrap(), 0, "still EOF");
}

#[test]
fn io_pipe_writer_close_with_error_surfaces_to_the_reader() {
    let (r, w) = io_pipe();
    w.close_with_error(Some(anyhow!("upstream failed"))).unwrap();
    w.close_with_error(Some(anyhow!("ignored second error"))).unwrap();
    let e = r.read_into(&mut [0u8; 4]).unwrap_err();
    assert_eq!(e.to_string(), "upstream failed");
}

#[test]
fn io_pipe_reader_close_breaks_the_writer() {
    let (r, w) = io_pipe();
    r.close().unwrap();
    let e = w.write_from(b"data").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
    assert_eq!(e.to_string(), "io: read/write on closed pipe");
    assert_eq!(r.read_into(&mut [0u8; 1]).unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    let (r, w) = io_pipe();
    r.close_with_error(Some(anyhow!("reader gone"))).unwrap();
    r.close_with_error(Some(anyhow!("second"))).unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().to_string(), "reader gone");
}

#[test]
fn io_pipe_reader_closing_unblocks_a_pending_writer() {
    let (r, w) = io_pipe();
    let writer = std::thread::spawn(move || w.write_from(b"blocked until read or closed"));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!writer.is_finished());
    r.close_with_error(Some(anyhow!("stop"))).unwrap();
    assert_eq!(writer.join().unwrap().unwrap_err().to_string(), "stop");
}

#[test]
fn io_pipe_second_write_waits_for_the_first_to_be_consumed() {
    let (r, w) = io_pipe();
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
        let n = r.read_into(&mut buffer).unwrap();
        got.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(first.join().unwrap().unwrap(), 5);
    assert_eq!(second.join().unwrap().unwrap(), 6);
    assert_eq!(got.len(), 11);
    // io::Read / io::Write adapters
    let (mut r, w) = io_pipe();
    std::thread::spawn(move || {
        let mut w = w;
        w.write_all(b"via trait").unwrap();
        w.flush().unwrap();
    });
    let mut s = [0u8; 9];
    r.read_exact(&mut s).unwrap();
    assert_eq!(&s, b"via trait");
}

#[test]
fn wait_pipe_blocks_the_reader_close_until_the_writer_closed() {
    let (r, mut w) = wait_pipe();
    let reader = std::thread::spawn(move || {
        let mut r = r;
        let mut all = Vec::new();
        r.read_to_end(&mut all).unwrap();
        // CloseWithError waits for the writer side to finish
        r.close_with_error(None).unwrap();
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
    let (r, w) = wait_pipe();
    let closer = std::thread::spawn(move || r.close_with_error(Some(anyhow!("reader done"))));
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
    Box::new(move |c| Box::pin(f(c)))
}

async fn wd(ctx: CancellationToken, timeout: Duration, f: WorkFn) -> anyhow::Result<u8> {
    with_deadline(ctx, timeout, f).await
}

#[tokio::test]
async fn with_deadline_returns_the_value_the_error_or_the_timeout() {
    let v = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(42) })).await.unwrap();
    assert_eq!(v, 42);
    let e = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Err(anyhow!("work failed")) })).await.unwrap_err();
    assert_eq!(e.to_string(), "work failed");
    let e = wd(
        CancellationToken::new(),
        Duration::from_millis(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.to_string(), "context deadline exceeded");
}

#[tokio::test]
async fn with_deadline_cancels_the_work_token_after_returning() {
    let seen = Arc::new(parking_lot::Mutex::new(None::<CancellationToken>));
    let s = seen.clone();
    let e = wd(
        CancellationToken::new(),
        Duration::from_millis(20),
        work(move |ctx| {
            *s.lock() = Some(ctx);
            async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(1)
            }
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.to_string(), "context deadline exceeded");
    assert!(seen.lock().as_ref().unwrap().is_cancelled(), "the work function is told to stop");
}

#[tokio::test]
async fn with_deadline_honors_the_parent_cancellation() {
    let parent = CancellationToken::new();
    let p = parent.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        p.cancel();
    });
    let e = wd(
        parent,
        Duration::from_secs(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(e.to_string(), "context canceled");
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
        let e = wd(CancellationToken::new(), Duration::from_secs(5), f).await.unwrap_err();
        assert_eq!(e.to_string(), want);
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) >= before + 3);
    // the runtime and later calls are unaffected
    assert_eq!(wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(1) })).await.unwrap(), 1);
}

#[tokio::test]
async fn panic_stack_dumps_are_capped_but_errors_keep_coming() {
    for _ in 0..(MAX_DEADLINE_WORK_PANIC_STACKS + 3) {
        let e = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { panic!("again") })).await.unwrap_err();
        assert_eq!(e.to_string(), "panic in deadline-bounded work: again");
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) > MAX_DEADLINE_WORK_PANIC_STACKS);
}

#[tokio::test]
async fn deadline_worker_runs_blocking_closures() {
    let w = new_deadline_worker(Duration::from_secs(5));
    w.run(|| Ok(())).await.unwrap();
    assert_eq!(w.run(|| Err(anyhow!("job failed"))).await.unwrap_err().to_string(), "job failed");
    let slow = new_deadline_worker(Duration::from_millis(20));
    let e = slow.run(|| Ok(())).await;
    assert!(e.is_ok(), "an immediate closure finishes inside the deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadline_writer_enforces_per_write_deadlines_and_remembers_failures() {
    let rec = Rec::closable();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: rec.clone(), delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"abc").await.unwrap(), 3);
    assert_eq!(rec.bytes(), b"abc");
    w.close().unwrap();
    assert!(rec.closed.load(Ordering::SeqCst));
    assert_eq!(w.write_from(b"more").await.unwrap_err().to_string(), "we are closed", "no reuse after Close");

    // a write that takes longer than the deadline
    let slow = Rec::closable();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: slow.clone(), delay: Duration::from_millis(300) }), Duration::from_millis(40));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "context deadline exceeded");
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), "context deadline exceeded", "the error is sticky");

    // a failing sink and a failing close
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_write: true, closable: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "disk full");
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_close: true, closable: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.close().unwrap_err().to_string(), "close failed");
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "close failed", "the close error is remembered");
}

struct DwSink {
    rec: Rec,
    delay: Duration,
}
impl Write for DwSink {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.delay);
        self.rec.write(p)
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
    let mut r: Box<dyn IoReadCloser> = Box::new(R(Cursor::new(b"ab".to_vec()), false));
    let mut s = String::new();
    r.read_to_string(&mut s).unwrap();
    r.close().unwrap();
    assert_eq!(s, "ab");
}

#[test]
fn writers_without_close_support_report_no_closer() {
    let mut d = DISCARD;
    assert!(d.as_closer().is_none());
    let mut v = Rec::default();
    assert!(v.as_closer().is_none());
    assert!(Rec::closable().as_closer().is_some());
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
    let (r, w) = wait_pipe();
    // Close is the io_PipeReader method reached through Deref: it does not wait for the writer
    r.close().unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    w.close_with_error(None).unwrap();
}

#[test]
fn skip_reader_with_a_large_read_buffer_skips_in_chunks() {
    let data: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    let mut r = new_skip_reader(Box::new(Cursor::new(data.clone())), 100_000);
    let mut buffer = vec![0u8; 40_000];
    let n = r.read(&mut buffer).unwrap();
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
    let e = w.write_from(b"x").await.unwrap_err().to_string();
    assert!(e.contains("panic"), "{e}");
    // the failure is remembered, later writes fail fast with the same error
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), e);
}
