use s3lite_kernel::internal::ioutil::*;
use anyhow::anyhow;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::ioutil::rec::Rec;
use crate::ioutil::flaky::Flaky;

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

pub(super) fn tempdir(tag: &str) -> std::path::PathBuf {
    let test_temp_dir = std::env::temp_dir().join(format!("s3lite_kernel_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&test_temp_dir);
    std::fs::create_dir_all(&test_temp_dir).unwrap();
    test_temp_dir
}
