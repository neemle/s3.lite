//! The rotating file writer (`logger::NewDir`).
use anyhow::Result;
use s3lite_logger::internal::logger::{self as logger, Options};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        Dir(std::env::temp_dir().join(format!("s3lite-logger-rotate-{}-{}", std::process::id(), n)))
    }
    fn options(&self, max: i64, compress: bool) -> Options {
        let counter = Arc::new(AtomicUsize::new(0));
        Options {
            directory: self.0.to_string_lossy().to_string(),
            maximum_file_size: max,
            file_name_func: Some(Arc::new(move || format!("log-{}.txt", counter.fetch_add(1, Ordering::SeqCst)))),
            compress: compress,
        }
    }
    fn files(&self) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }
    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn bytes_are_written_to_the_first_file_until_it_is_full() -> Result<()> {
    let d = Dir::new();
    let w = logger::new_dir(d.options(100, false))?;
    assert_eq!(d.files(), vec!["log-0.txt"], "the first file exists right after creation");
    w.write_from(b"hello ")?;
    w.write_from(b"world")?;
    wait_for("the file content", || d.read("log-0.txt") == b"hello world");
    w.close()?;
    Ok(())
}

#[test]
fn a_full_file_is_closed_and_the_next_one_continues_the_stream() -> Result<()> {
    let d = Dir::new();
    let w = logger::new_dir(d.options(10, false))?;
    let data: Vec<u8> = (b'a'..=b'y').collect(); // 25 bytes
    w.write_from(&data)?;
    wait_for("three files", || d.files().len() == 3 && d.read("log-2.txt").len() == 5);
    assert_eq!(d.read("log-0.txt"), &data[..10]);
    assert_eq!(d.read("log-1.txt"), &data[10..20]);
    assert_eq!(d.read("log-2.txt"), &data[20..]);
    w.close()?;
    Ok(())
}

#[test]
fn rotated_files_are_gzipped_when_compression_is_on() -> Result<()> {
    use std::io::Read;
    let d = Dir::new();
    let w = logger::new_dir(d.options(8, true))?;
    w.write_from(b"0123456789abcdef")?; // 16 bytes: two full files
    wait_for("the compressed first file", || d.files().contains(&"log-0.txt.gz".to_string()) && d.files().contains(&"log-2.txt".to_string()));
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&d.read("log-0.txt.gz")[..]).read_to_end(&mut plain)?;
    assert_eq!(plain, b"01234567");
    assert!(!d.files().contains(&"log-0.txt".to_string()), "the plain file is removed after compression");
    w.close()?;
    Ok(())
}

/// Go's `listen` loop kept rotating on the closed pipe forever (a busy loop creating files); the port stops.
#[test]
fn closing_the_writer_stops_the_rotation_and_rejects_new_writes() -> Result<()> {
    let d = Dir::new();
    let w = logger::new_dir(d.options(1000, false))?;
    w.write_from(b"abc")?;
    w.close()?;
    std::thread::sleep(Duration::from_millis(300));
    let files = d.files();
    assert_eq!(files, vec!["log-0.txt"], "no file is created after Close");
    assert_eq!(d.read("log-0.txt"), b"abc", "accepted writes are flushed");
    assert!(w.write_from(b"late").is_err());
    Ok(())
}

#[test]
fn creating_a_writer_in_an_unusable_directory_fails() {
    let d = Dir::new();
    std::fs::write(&d.0, b"i am a file").unwrap();
    let error = logger::new_dir(d.options(10, false)).err().unwrap();
    assert!(error.to_string().contains("could not be created"), "{error}");
    std::fs::remove_file(&d.0).unwrap();
}

#[test]
fn the_default_file_name_is_a_timestamp_with_the_log_extension() {
    let n = logger::default_filename_func();
    assert!(n.starts_with("s3lite-") && n.ends_with(".log"), "{n}");
}
