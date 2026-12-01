//! PORT OF go-src/internal/logger/logrotate.go (239 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::logger::logger::ERROR_KIND;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;

use std::io::{Write};


use crate::admin_types::logger::log;
use crate::internal::ioutil as xioutil;

pub fn default_filename_func() -> String {
    format!("s3lite-{}.log", format!("{:X}", Timestamp::now().timestamp_nanos_opt().unwrap_or(0)))
}

// Options define configuration options for Writer
#[derive(Clone, Default)]
pub struct Options {
    // Directory defines the directory where log files will be written to.
    // If the directory does not exist, it will be created.
    pub directory: String,

    // MaximumFileSize defines the maximum size of each log file in bytes.
    pub maximum_file_size: i64,

    // FileNameFunc specifies the name a new file will take.
    // FileNameFunc must ensure collisions in filenames do not occur.
    // Do not rely on timestamps to be unique, high throughput writes
    // may fall on the same timestamp.
    // Eg.
    // 	2020-03-28_15-00-945-<random-hash>.log
    // When FileNameFunc is not specified, DefaultFilenameFunc will be used.
    pub file_name_func: Option<Arc<dyn Fn() -> String + Send + Sync>>,

    // Compress specify if you want the logs to be compressed after rotation.
    pub compress: bool,
}

// logFile - stand-in for *os.File (keeps the name after Close, like Go's File.Name()).
struct LogFile {
    name: String,
    // None once the file is closed
    file: Option<std::fs::File>,
}

impl LogFile {
    // Creates the next log file of the writer: the name comes from `file_name_func`, else from the default one.
    fn create_next(options: &Options) -> Result<LogFile> {
        let file_name = match &options.file_name_func {
            Some(file_name_func) => file_name_func(),
            None => default_filename_func(),
        };
        let path = std::path::Path::new(&options.directory).join(file_name).to_string_lossy().to_string();
        let file = new_file(&path).map_err(|error| anyhow!("unable to create new file at {path}: {error}"))?;
        Ok(LogFile { name: path, file: Some(file) })
    }
}

// Writer is a concurrency-safe writer with file rotation.
pub struct Writer {
    // opts are the configuration options for this Writer
    opts: parking_lot::Mutex<Options>,

    // f is the currently open file used for appends.
    // Writes to f are only synchronized once Close() is called,
    // or when files are being rotated.
    f: parking_lot::Mutex<LogFile>,

    pw: xioutil::PipeWriter,
    pr: xioutil::PipeReader,

    // the thread running `listen`; Close joins it so that every accepted write reaches the file first
    listener: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Writer {
    // Write writes p into the current file, rotating if necessary.
    // Write is non-blocking, if the writer's queue is not full.
    // Write is blocking otherwise.
    pub fn write_from(&self, buffer: &[u8]) -> std::io::Result<usize> {
        self.pw.write_from(buffer)
    }

    // Close closes the writer.
    // Any accepted writes will be flushed. Any new writes will be rejected.
    // Once Close() exits, files are synchronized to disk.
    pub fn close(&self) -> Result<()> {
        let _ = self.pw.close_with_error(None);

        // Go closes the file right away, so bytes the listener has read but not written yet were lost. The listener
        // ends on its own once it reads the end of the closed pipe: wait for it.
        // Hold this lock until the file is closed so a concurrent close also waits for the listener.
        let mut listener = self.listener.lock();
        if let Some(thread) = listener.take() {
            let _ = thread.join();
        }

        self.close_current_file()
    }

    // listen copies the pipe into the current file and rotates after every full file. It returns once the writer is
    // closed (Go's listen keeps looping on the closed pipe and rotates forever; see `copyOne`).
    fn listen(&self) {
        loop {
            let closed = match self.copy_one() {
                Ok(closed) => closed,
                Err(error) => {
                    self.report_err("write to", &error);
                    false
                }
            };
            if closed {
                return;
            }
            if let Err(error) = self.rotate() {
                self.report_err("rotate", &error);
            }
        }
    }

    // copyOne copies up to MaximumFileSize bytes from the pipe into the current file. Returns true when the pipe was
    // closed before the file was full (nothing is left to read, so there is nothing to rotate for).
    fn copy_one(&self) -> Result<bool> {
        let max = self.opts.lock().maximum_file_size;
        // var r io.Reader = w.pr; if max > 0 { r = io.LimitReader(w.pr, max) }
        let mut remaining: i64 = if max > 0 { max } else { i64::MAX };
        let mut buffer = vec![0u8; 32 * 1024];
        while remaining > 0 {
            let want = std::cmp::min(buffer.len() as i64, remaining) as usize;
            // a pipe that was closed with an error ends the stream like a closed one: nothing more will be read
            let n = self.pr.read_into(&mut buffer[..want]).unwrap_or(0);
            if n == 0 {
                return Ok(true);
            }
            remaining -= n as i64;
            // after a failed rotation there is no open file: the bytes are dropped
            if let Some(file) = self.f.lock().file.as_mut() {
                file.write_all(&buffer[..n])?;
            }
        }
        Ok(false)
    }

    // The name of the current log file (kept after it was closed).
    fn current_name(&self) -> String {
        self.f.lock().name.clone()
    }

    // reportErr writes an error entry in JSON form to stderr (the log file itself is what failed).
    fn report_err(&self, what: &str, err: &Error) {
        report_error(format!("unable to {what} log file {}: {err}", self.current_name()));
    }

    fn close_current_file(&self) -> Result<()> {
        let mut current = self.f.lock();
        match current.file.take() {
            Some(file) => {
                drop(file); // w.f.Close()
                Ok(())
            }
            None => Err(anyhow!("unable to close current log file: close {}: file already closed", current.name)),
        }
    }

    // Compresses the finished file next to itself (`<name>.gz`) and removes the original; a no-op without Options.compress.
    fn compress(&self) -> Result<()> {
        if !self.opts.lock().compress {
            return Ok(());
        }
        Ok(gzip_and_remove(&self.current_name())?)
    }

    fn rotate(&self) -> Result<()> {
        // A failed rotation can leave no open file. Still try to open the next one.
        if self.close_current_file().is_ok()
            && let Err(error) = self.compress()
        {
            report_error(format!("unable to compress log file {}: {error}, ignoring and moving on", self.current_name()));
        }

        let options = self.opts.lock().clone();
        *self.f.lock() = LogFile::create_next(&options)?;
        Ok(())
    }
}

// Writes `<path>.gz` (synced to disk) with the compressed content of `path`, then removes `path`.
fn gzip_and_remove(path: &str) -> std::io::Result<()> {
    gzip_and_remove_with(path, std::fs::File::sync_all)
}

fn gzip_and_remove_with(path: &str, sync: fn(&std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut reader = std::fs::File::open(path)?;
    let mut encoder = flate2::write::GzEncoder::new(std::fs::File::create(path.to_string() + ".gz")?, flate2::Compression::default());
    // Persist to disk any caches.
    std::io::copy(&mut reader, &mut encoder).and_then(|_| encoder.finish()).and_then(|compressed| sync(&compressed))?;
    // Attempt to remove after all fd's are closed (the reader is closed first).
    drop(reader);
    std::fs::remove_file(path)
}

// Writes an error entry in JSON form to stderr: the log file is what failed, so the message cannot go there.
fn report_error(message: String) {
    let entry = log::Entry {
        level: ERROR_KIND.to_string(),
        message: message.clone(),
        time: Timestamp::now(),
        trace: Some(log::Trace { message, ..Default::default() }),
        ..Default::default()
    };
    // var stdErrEnc = json.NewEncoder(os.Stderr); an entry of strings always serializes
    let _ = writeln!(std::io::stderr(), "{}", serde_json::to_string(&entry).unwrap_or_default());
}

// NewDir creates a new concurrency safe Writer which performs log rotation.
pub fn new_dir(opts: Options) -> Result<Arc<Writer>> {
    std::fs::create_dir_all(&opts.directory)
        .map_err(|error| anyhow!("directory {} does not exist and could not be created: {}", opts.directory, error))?;

    let first_file = LogFile::create_next(&opts).map_err(|error| anyhow!("Failed to create log file: {error}"))?;

    let (pr, pw) = xioutil::wait_pipe();

    let w = Arc::new(Writer {
        opts: parking_lot::Mutex::new(opts),
        f: parking_lot::Mutex::new(first_file),
        pw,
        pr,
        listener: parking_lot::Mutex::new(None),
    });

    let w2 = w.clone();
    *w.listener.lock() = Some(std::thread::spawn(move || w2.listen())); // go w.listen()

    Ok(w)
}

fn new_file(path: &str) -> Result<std::fs::File> {
    // os.OpenFile(path, os.O_WRONLY|os.O_TRUNC|os.O_CREATE|os.O_SYNC, 0o666)
    let mut oo = std::fs::OpenOptions::new();
    oo.write(true).truncate(true).create(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        oo.custom_flags(libc::O_SYNC).mode(0o666);
    }
    Ok(oo.open(path)?)
}

#[cfg(test)]
#[path = "logrotate_tests.rs"]
mod tests;
