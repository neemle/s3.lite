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
        let mut dir: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().to_string()).collect();
        dir.sort();
        dir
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
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(100, false))?;
    assert_eq!(dir.files(), vec!["log-0.txt"], "the first file exists right after creation");
    w.write_from(b"hello ")?;
    w.write_from(b"world")?;
    wait_for("the file content", || dir.read("log-0.txt") == b"hello world");
    w.close()?;
    Ok(())
}

#[test]
fn a_full_file_is_closed_and_the_next_one_continues_the_stream() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(10, false))?;
    let data: Vec<u8> = (b'a'..=b'y').collect(); // 25 bytes
    w.write_from(&data)?;
    wait_for("three files", || dir.files().len() == 3 && dir.read("log-2.txt").len() == 5);
    assert_eq!(dir.read("log-0.txt"), &data[..10]);
    assert_eq!(dir.read("log-1.txt"), &data[10..20]);
    assert_eq!(dir.read("log-2.txt"), &data[20..]);
    w.close()?;
    Ok(())
}

#[test]
fn rotated_files_are_gzipped_when_compression_is_on() -> Result<()> {
    use std::io::Read;
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(8, true))?;
    w.write_from(b"0123456789abcdef")?; // 16 bytes: two full files
    wait_for("the compressed first file", || dir.files().contains(&"log-0.txt.gz".to_string()) && dir.files().contains(&"log-2.txt".to_string()));
    let mut plain = Vec::new();
    flate2::read::GzDecoder::new(&dir.read("log-0.txt.gz")[..]).read_to_end(&mut plain)?;
    assert_eq!(plain, b"01234567");
    assert!(!dir.files().contains(&"log-0.txt".to_string()), "the plain file is removed after compression");
    w.close()?;
    Ok(())
}

/// Go's `listen` loop kept rotating on the closed pipe forever (a busy loop creating files); the port stops.
#[test]
fn closing_the_writer_stops_the_rotation_and_rejects_new_writes() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(1000, false))?;
    w.write_from(b"abc")?;
    w.close()?;
    std::thread::sleep(Duration::from_millis(300));
    let files = dir.files();
    assert_eq!(files, vec!["log-0.txt"], "no file is created after Close");
    assert_eq!(dir.read("log-0.txt"), b"abc", "accepted writes are flushed");
    assert!(w.write_from(b"late").is_err());
    Ok(())
}

#[test]
fn creating_a_writer_in_an_unusable_directory_fails() {
    let dir = Dir::new();
    std::fs::write(&dir.0, b"i am a file").unwrap();
    let error = logger::new_dir(dir.options(10, false)).err().unwrap();
    assert!(error.to_string().contains("could not be created"), "{error}");
    std::fs::remove_file(&dir.0).unwrap();
}

#[test]
fn the_default_file_name_is_a_timestamp_with_the_log_extension() {
    let n = logger::default_filename_func();
    assert!(n.starts_with("s3lite-") && n.ends_with(".log"), "{n}");
}

#[test]
fn without_a_name_function_the_default_name_is_used_and_an_unlimited_size_never_rotates() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(Options { directory: dir.0.to_string_lossy().to_string(), maximum_file_size: 0, file_name_func: None, compress: false })?;
    let big = vec![b'x'; 100_000];
    w.write_from(&big)?;
    w.close()?;
    let files = dir.files();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(files[0].starts_with("s3lite-") && files[0].ends_with(".log"), "{files:?}");
    assert_eq!(dir.read(&files[0]).len(), 100_000);
    Ok(())
}

#[test]
fn closing_twice_reports_the_file_that_is_already_closed() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(100, false))?;
    w.close()?;
    let error = w.close().unwrap_err();
    assert!(error.to_string().contains("log-0.txt: file already closed"), "{error}");
    Ok(())
}

#[test]
fn a_first_file_that_cannot_be_created_fails_the_writer() {
    let dir = Dir::new();
    let options = Options { file_name_func: Some(Arc::new(|| "no-such-directory/log.txt".to_string())), ..dir.options(10, false) };
    let error = logger::new_dir(options).err().unwrap();
    assert!(error.to_string().contains("Failed to create log file: unable to create new file at"), "{error}");
}

/// A file that cannot take the bytes is reported on stderr and the writer keeps going.
#[test]
fn a_write_error_is_reported_and_the_writer_stays_usable() -> Result<()> {
    let dir = Dir::new();
    let options = Options { file_name_func: Some(Arc::new(|| "/dev/full".to_string())), ..dir.options(1000, false) };
    let w = logger::new_dir(options)?;
    w.write_from(b"does not fit")?;
    w.write_from(b"neither")?;
    w.close()?;
    Ok(())
}

#[test]
fn a_failed_rotation_drops_the_bytes_until_the_writer_is_closed() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(4, false))?;
    std::fs::remove_dir_all(&dir.0)?;
    w.write_from(b"abcd")?; // fills the file, the next one cannot be created
    w.write_from(b"efgh")?; // no open file: dropped, and the rotation reports that the file is closed
    let error = w.close().unwrap_err();
    assert!(error.to_string().contains("file already closed"), "{error}");
    Ok(())
}

#[test]
fn a_file_that_cannot_be_compressed_is_reported_and_the_rotation_goes_on() -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(4, true))?;
    std::fs::remove_file(dir.0.join("log-0.txt"))?; // nothing left to compress
    w.write_from(b"abcd")?;
    wait_for("the next file", || dir.files().contains(&"log-1.txt".to_string()));
    w.close()?;
    Ok(())
}

/// Rotates one file of `content` while `<name>.gz` of the finished file is prepared by `prepare`.
fn rotate_while_the_copy_is(content: &[u8], prepare: impl Fn(&Dir)) -> Result<()> {
    let dir = Dir::new();
    let w = logger::new_dir(dir.options(content.len() as i64, true))?;
    prepare(&dir);
    w.write_from(content)?;
    wait_for("the next file", || dir.files().contains(&"log-1.txt".to_string()));
    w.close()?;
    Ok(())
}

/// The compressed copy goes where `<name>.gz` points: a directory, a full device, a device that cannot be synced.
#[test]
fn every_step_of_the_compression_can_fail_without_stopping_the_writer() -> Result<()> {
    use std::os::unix::fs::symlink;
    rotate_while_the_copy_is(b"tiny", |item| std::fs::create_dir(item.0.join("log-0.txt.gz")).unwrap())?; // cannot be created
    rotate_while_the_copy_is(b"tiny", |item| symlink("/dev/full", item.0.join("log-0.txt.gz")).unwrap())?; // cannot be written
    rotate_while_the_copy_is(b"tiny", |item| symlink("/dev/null", item.0.join("log-0.txt.gz")).unwrap())?; // cannot be synced
    Ok(())
}
