use super::{Options, Writer, new_dir};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

const CHANNEL_TIMEOUT: Duration = Duration::from_secs(5);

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
