use super::{Options, Writer, gzip_and_remove, gzip_and_remove_with, new_dir};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

const CHANNEL_TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn default_file_name_keeps_all_bytes_when_rotation_is_disabled() {
    let directory = LogDirectory::new();
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        ..Default::default()
    }).unwrap();
    let path = PathBuf::from(writer.current_name());

    writer.write_from(b"first\n").unwrap();
    writer.write_from(b"second\n").unwrap();
    writer.close().unwrap();

    let name = path.file_name().unwrap().to_str().unwrap();
    let stamp = name.strip_prefix("s3lite-").unwrap().strip_suffix(".log").unwrap();
    assert!(i64::from_str_radix(stamp, 16).unwrap() > 0);
    assert_eq!(std::fs::read(path).unwrap(), b"first\nsecond\n");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn log_rotation_keeps_an_uncompressed_file_when_gzip_creation_fails() {
    let directory = LogDirectory::new();
    std::fs::create_dir(directory.path().join("rotation-0.log.gz")).unwrap();
    let next = AtomicUsize::new(0);
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        maximum_file_size: 4,
        file_name_func: Some(Arc::new(move || format!("rotation-{}.log", next.fetch_add(1, Ordering::Relaxed)))),
        compress: true,
    }).unwrap();

    writer.write_from(b"headtailend").unwrap();
    writer.close().unwrap();

    assert_eq!(std::fs::read(directory.path().join("rotation-0.log")).unwrap(), b"head");
    let file = std::fs::File::open(directory.path().join("rotation-1.log.gz")).unwrap();
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(file).read_to_end(&mut decoded).unwrap();
    assert_eq!(decoded, b"tail");
    assert!(!directory.path().join("rotation-1.log").exists());
    assert_eq!(std::fs::read(directory.path().join("rotation-2.log")).unwrap(), b"end");
}

#[test]
fn gzip_keeps_the_original_until_the_compressed_file_is_synced() {
    let directory = LogDirectory::new();
    let path = directory.path().join("rotated.log");
    let name = path.to_str().unwrap();
    let missing = gzip_and_remove(name).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(!directory.path().join("rotated.log.gz").exists());
    std::fs::write(&path, b"log still needed").unwrap();

    let unsynced = gzip_and_remove_with(name, |_| Err(std::io::Error::other("disk synchronization failed")))
        .unwrap_err();

    assert_eq!(unsynced.to_string(), "disk synchronization failed");
    assert_eq!(std::fs::read(path).unwrap(), b"log still needed");
}

#[test]
fn a_file_write_error_rotates_the_writer_to_a_new_file() {
    let directory = LogDirectory::new();
    let next = AtomicUsize::new(0);
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        maximum_file_size: 4,
        file_name_func: Some(Arc::new(move || format!("rotation-{}.log", next.fetch_add(1, Ordering::Relaxed)))),
        compress: false,
    }).unwrap();
    writer.f.lock().file = Some(std::fs::File::open(directory.path().join("rotation-0.log")).unwrap());

    writer.write_from(b"headend").unwrap();
    writer.close().unwrap();

    assert!(std::fs::read(directory.path().join("rotation-0.log")).unwrap().is_empty());
    assert_eq!(std::fs::read(directory.path().join("rotation-1.log")).unwrap(), b"end");
}

#[test]
fn opening_a_log_writer_reports_an_unusable_directory_or_first_filename() {
    let directory = LogDirectory::new();
    let file = directory.path().join("a-file");
    std::fs::write(&file, []).unwrap();
    let invalid_directory = new_dir(Options { directory: file.to_string_lossy().into_owned(), ..Default::default() });
    assert!(invalid_directory.err().unwrap().to_string().contains("could not be created"));

    let invalid_file = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        file_name_func: Some(Arc::new(|| "missing-directory/first.log".into())),
        ..Default::default()
    });
    assert!(invalid_file.err().unwrap().to_string().contains("Failed to create log file"));
}

#[test]
fn later_rotation_recovers_after_a_log_file_cannot_be_created() {
    let directory = LogDirectory::new();
    let next = AtomicUsize::new(0);
    let name = Arc::new(move || match next.fetch_add(1, Ordering::Relaxed) {
        1 => "missing-parent/rotation-1.log".to_owned(),
        number => format!("rotation-{number}.log"),
    });
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        maximum_file_size: 4,
        file_name_func: Some(name),
        compress: false,
    })
    .unwrap();

    assert_eq!(writer.write_from(b"111122223333").unwrap(), 12);
    let closed = writer.close();

    assert_eq!(std::fs::read(directory.path().join("rotation-0.log")).unwrap(), b"1111");
    assert_eq!(std::fs::read(directory.path().join("rotation-2.log")).unwrap(), b"3333");
    closed.unwrap();
}

#[test]
fn overlapping_closes_wait_for_an_in_progress_log_rotation() {
    let directory = LogDirectory::new();
    let (name, rotating, resume) = block_the_second_file_name();
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        maximum_file_size: 4,
        file_name_func: Some(Arc::new(name)),
        compress: false,
    })
    .unwrap();
    assert_eq!(writer.write_from(b"head").unwrap(), 4);
    rotating.recv_timeout(CHANNEL_TIMEOUT).unwrap();

    let (entered, started) = channel();
    let (finished, completed) = channel();
    let closers = [
        spawn_close(&writer, entered.clone(), finished.clone()),
        spawn_close(&writer, entered, finished),
    ];
    started.recv_timeout(CHANNEL_TIMEOUT).unwrap();
    started.recv_timeout(CHANNEL_TIMEOUT).unwrap();
    let returned_while_rotating = completed.recv_timeout(Duration::from_secs(1)).is_ok();
    resume.send(()).unwrap();
    let outcomes = closers.map(|closer| closer.join().unwrap());

    assert!(!returned_while_rotating);
    assert_eq!(outcomes.into_iter().filter(Result::is_ok).count(), 1);
    assert_eq!(std::fs::read(directory.path().join("rotation-0.log")).unwrap(), b"head");
}

fn block_the_second_file_name() -> (impl Fn() -> String + Sync + Send, Receiver<()>, Sender<()>) {
    let next = AtomicUsize::new(0);
    let (enter, entered) = channel();
    let (resume, blocked) = channel();
    let blocked = parking_lot::Mutex::new(blocked);
    let name = move || {
        let number = next.fetch_add(1, Ordering::Relaxed);
        if number == 1 {
            enter.send(()).unwrap();
            blocked.lock().recv_timeout(CHANNEL_TIMEOUT).unwrap();
        }
        format!("rotation-{number}.log")
    };
    (name, entered, resume)
}

fn spawn_close(writer: &Arc<Writer>, entered: Sender<()>, finished: Sender<()>) -> JoinHandle<anyhow::Result<()>> {
    let writer = writer.clone();
    std::thread::spawn(move || {
        entered.send(()).unwrap();
        let result = writer.close();
        finished.send(()).unwrap();
        result
    })
}

struct LogDirectory(PathBuf);

impl LogDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-logrotate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for LogDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
