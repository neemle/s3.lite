//! PORT OF go-src/internal/logger/logrotate.go (239 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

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
pub(crate) struct LogFile {
    pub name: String,
    pub file: Option<std::fs::File>,
}

// Writer is a concurrency-safe writer with file rotation.
pub struct Writer {
    // opts are the configuration options for this Writer
    pub opts: parking_lot::Mutex<Options>,

    // f is the currently open file used for appends.
    // Writes to f are only synchronized once Close() is called,
    // or when files are being rotated.
    pub(crate) f: parking_lot::Mutex<Option<LogFile>>,

    pub pw: xioutil::PipeWriter,
    pub pr: xioutil::PipeReader,

    // the thread running `listen`; Close joins it so that every accepted write reaches the file first
    pub listener: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>,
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
        let listener = self.listener.lock().take();
        if let Some(listener) = listener {
            let _ = listener.join();
        }

        if self.f.lock().is_some() {
            self.close_current_file()?;
        }

        Ok(())
    }

    // listen copies the pipe into the current file and rotates after every full file. It returns once the writer is
    // closed (Go's listen keeps looping on the closed pipe and rotates forever; see `copyOne`).
    pub fn listen(&self) {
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
            let n = self.pr.read_into(&mut buffer[..want])?;
            if n == 0 {
                return Ok(true);
            }
            remaining -= n as i64;
            let mut f = self.f.lock();
            if let Some(file) = f.as_mut().and_then(|lf| lf.file.as_mut()) {
                file.write_all(&buffer[..n])?;
            }
        }
        Ok(false)
    }

    // reportErr writes an error entry in JSON form to stderr (the log file itself is what failed).
    fn report_err(&self, what: &str, err: &Error) {
        let name = self.f.lock().as_ref().map(|lf| lf.name.clone()).unwrap_or_default();
        let msg = format!("unable to {what} log file {name}: {err}");
        std_err_enc_encode(&log::Entry {
            level: ERROR_KIND.to_string(),
            message: msg.clone(),
            time: Timestamp::now(),
            trace: Some(log::Trace { message: msg, ..Default::default() }),
            ..Default::default()
        });
    }

    pub(crate) fn close_current_file(&self) -> Result<()> {
        let mut guard = self.f.lock();
        if let Some(lf) = guard.as_mut() {
            match lf.file.take() {
                Some(file) => {
                    drop(file); // w.f.Close()
                }
                None => {
                    return Err(anyhow!("unable to close current log file: close {}: file already closed", lf.name));
                }
            }
        }

        Ok(())
    }

    pub fn compress(&self) -> Result<()> {
        if !self.opts.lock().compress {
            return Ok(());
        }

        let old_lg_file = self.f.lock().as_ref().map(|lf| lf.name.clone()).unwrap_or_default();
        let mut reader = std::fs::File::open(&old_lg_file)?;

        let gw = std::fs::File::create(old_lg_file.clone() + ".gz")?;

        let mut wc = flate2::write::GzEncoder::new(gw, flate2::Compression::default());
        std::io::copy(&mut reader, &mut wc)?;

        let gw = wc.finish()?;

        // Persist to disk any caches.
        gw.sync_all()?;

        // close everything before we delete.
        drop(gw);
        drop(reader);

        // Attempt to remove after all fd's are closed.
        std::fs::remove_file(&old_lg_file)?;
        Ok(())
    }

    pub fn rotate(&self) -> Result<()> {
        if self.f.lock().is_some() {
            self.close_current_file()?;

            // This function is a no-op if opts.Compress is false
            // writes an error in JSON form to stderr, if we cannot
            // compress.
            if let Err(error) = self.compress() {
                let name = self.f.lock().as_ref().map(|lf| lf.name.clone()).unwrap_or_default();
                let msg = format!("unable to compress log file {name}: {error}, ignoring and moving on");
                std_err_enc_encode(&log::Entry {
                    level: ERROR_KIND.to_string(),
                    message: msg.clone(),
                    time: Timestamp::now(),
                    trace: Some(log::Trace { message: msg, ..Default::default() }),
                    ..Default::default()
                });
            }
        }

        let (dir, fnf) = {
            let options = self.opts.lock();
            (options.directory.clone(), options.file_name_func.clone())
        };
        let path = std::path::Path::new(&dir).join((fnf.unwrap())()).to_string_lossy().to_string();
        let f = match new_file(&path) {
            Ok(f) => f,
            Err(error) => return Err(anyhow!("unable to create new file at {path}: {error}")),
        };

        *self.f.lock() = Some(LogFile { name: path, file: Some(f) });

        Ok(())
    }
}

// var stdErrEnc = json.NewEncoder(os.Stderr)
pub(crate) fn std_err_enc_encode(entry: &log::Entry) {
    if let Ok(text) = serde_json::to_string(entry) {
        let _ = writeln!(std::io::stderr(), "{text}");
    }
}

// NewDir creates a new concurrency safe Writer which performs log rotation.
pub fn new_dir(opts: Options) -> Result<Arc<Writer>> {
    let mut opts = opts;
    if let Err(error) = std::fs::create_dir_all(&opts.directory) {
        return Err(anyhow!("directory {} does not exist and could not be created: {}", opts.directory, error));
    }

    if opts.file_name_func.is_none() {
        opts.file_name_func = Some(Arc::new(default_filename_func));
    }

    let (pr, pw) = xioutil::wait_pipe();

    let w = Arc::new(Writer {
        opts: parking_lot::Mutex::new(opts),
        f: parking_lot::Mutex::new(None),
        pw,
        pr,
        listener: parking_lot::Mutex::new(None),
    });

    if w.f.lock().is_none()
        && let Err(error) = w.rotate() {
            return Err(anyhow!("Failed to create log file: {error}"));
        }

    let w2 = w.clone();
    *w.listener.lock() = Some(std::thread::spawn(move || w2.listen())); // go w.listen()

    Ok(w)
}

pub(crate) fn new_file(path: &str) -> Result<std::fs::File> {
    // os.OpenFile(path, os.O_WRONLY|os.O_TRUNC|os.O_CREATE|os.O_SYNC, 0o666)
    let mut oo = std::fs::OpenOptions::new();
    oo.write(true).truncate(true).create(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        oo.custom_flags(libc::O_SYNC).mode(0o666);
    }
    Ok(oo.open(path)?)
}
