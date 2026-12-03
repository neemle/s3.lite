use super::super::TEST_LOGGER_GLOBALS;
use super::super::{enable_json, enable_quiet, fatal_if, is_json, register_error};
use super::*;
use parking_lot::{Mutex, MutexGuard};
use std::io::{self, Write};

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct TestConsole {
    _serial: MutexGuard<'static, ()>,
    capture: Capture,
    exits: Arc<Mutex<Vec<i32>>>,
    previous_output: Box<dyn Write + Send>,
    previous_exit: Arc<dyn Fn(i32) + Send + Sync>,
    previous_flags: [bool; 3],
}

impl TestConsole {
    fn capture() -> Self {
        let serial = TEST_LOGGER_GLOBALS.lock();
        let capture = Capture::default();
        let previous_output = std::mem::replace(&mut *OUTPUT.lock(), Box::new(capture.clone()));
        let exits = Arc::new(Mutex::new(Vec::new()));
        let codes = exits.clone();
        let previous_exit = std::mem::replace(&mut *EXIT_FUNC.write(), Arc::new(move |code| codes.lock().push(code)));
        let previous_flags = [&DISABLE_LOG, &JSON_FLAG, &QUIET_FLAG].map(|flag| flag.swap(false, Ordering::SeqCst));
        Self {
            _serial: serial,
            capture,
            exits,
            previous_output,
            previous_exit,
            previous_flags,
        }
    }

    fn text(&self) -> String {
        String::from_utf8(self.capture.0.lock().clone()).unwrap()
    }

    fn entries(&self) -> Vec<log::Entry> {
        self.text()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for TestConsole {
    fn drop(&mut self) {
        std::mem::swap(&mut *OUTPUT.lock(), &mut self.previous_output);
        std::mem::swap(&mut *EXIT_FUNC.write(), &mut self.previous_exit);
        for (flag, previous) in [&DISABLE_LOG, &JSON_FLAG, &QUIET_FLAG]
            .into_iter()
            .zip(self.previous_flags)
        {
            flag.store(previous, Ordering::SeqCst);
        }
    }
}

#[test]
fn json_console_entries_keep_the_level_message_and_relevant_source() {
    let console = TestConsole::capture();
    JSON_FLAG.store(true, Ordering::SeqCst);
    warning("\x1b[31mqueue lagging\x1b[0m", &[]);
    error("", &[&"missing ", &"destination"]);
    info("quota %d%% used", &[&50]);
    startup("ready", &[]);

    let entries = console.entries();
    let [warning, error, info, startup] = entries.as_slice() else {
        panic!("expected four console entries")
    };
    assert_eq!((&*warning.level, &*warning.message), (WARNING_KIND, "queue lagging"));
    assert_eq!((&*error.level, &*error.message), (ERROR_KIND, "missing destination"));
    assert_eq!((&*info.level, &*info.message), (INFO_KIND, "quota 50% used"));
    assert_eq!((&*startup.level, &*startup.message), (INFO_KIND, "ready"));
    assert!(!warning.trace.as_ref().unwrap().source.is_empty());
    assert!(!error.trace.as_ref().unwrap().source.is_empty());
    assert!(info.trace.is_none() && startup.trace.is_none());
    assert!(console.exits.lock().is_empty());
}

#[test]
fn quiet_console_still_prints_warnings_and_errors() {
    let console = TestConsole::capture();
    QUIET_FLAG.store(true, Ordering::SeqCst);
    info("hidden progress", &[]);
    startup("hidden startup", &[]);
    warning("disk at 90%", &[]);
    error("retry %d", &[&3]);

    assert_eq!(console.text(), "WARN: disk at 90%\nERRO: retry 3\n");
}

#[test]
fn disabled_console_ignores_nonfatal_messages() {
    let console = TestConsole::capture();
    DISABLE_LOG.store(true, Ordering::SeqCst);
    info("progress", &[]);
    startup("startup", &[]);
    warning("warning", &[]);
    error("error", &[]);

    assert_eq!(console.text(), "");
}

#[test]
fn json_fatal_logs_a_trace_and_delivers_the_exit_code() {
    let console = TestConsole::capture();
    JSON_FLAG.store(true, Ordering::SeqCst);
    log_fatal(
        Some(&anyhow::anyhow!("disk is read only")),
        "",
        &[&"opening ", &"queue"],
    );
    log_fatal(None::<&Error>, "", &[]);

    let entries = console.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].level, FATAL_KIND);
    assert!(entries[0].message.contains("opening queue"));
    assert!(entries[0].message.contains("disk is read only"));
    assert!(!entries[0].trace.as_ref().unwrap().source.is_empty());
    assert!(entries[1].message.contains("a fatal error"));
    assert_eq!(*console.exits.lock(), [1, 1]);
}

#[test]
fn the_pretty_fatal_banner_can_replace_its_exit_callback() {
    let console = TestConsole::capture();
    let entries = console.exits.clone();
    *EXIT_FUNC.write() = Arc::new(move |code| {
        entries.lock().push(code);
        *EXIT_FUNC.try_write().expect("exit callback may replace itself") = Arc::new(|_| {});
    });
    fatal(&anyhow::anyhow!("permission denied"), "open %s", &[&"queue"]);

    let text = console.text();
    assert!(text.contains("FATAL"));
    assert!(text.contains("msg: open queue"));
    assert!(text.contains("permission denied"));
    assert_eq!(*console.exits.lock(), [1]);
}

#[test]
fn enabling_quiet_and_json_updates_console_output_at_runtime() {
    let console = TestConsole::capture();
    assert!(!is_json());
    info("ready", &[]);
    startup("", &[]);
    enable_quiet();
    info("hidden progress", &[]);
    assert_eq!(console.text(), "INFO: ready\n\n");

    enable_json();
    warning("an incomplete ANSI sequence: \x1b[", &[]);

    assert!(is_json());
    assert!(QUIET_FLAG.load(Ordering::SeqCst));
    assert!(!color::is_terminal());
    let output = console.text();
    let last: log::Entry = serde_json::from_str(output.lines().last().unwrap()).unwrap();
    assert_eq!(last.message, "an incomplete ANSI sequence: \x1b[");
}

#[test]
fn fatal_if_only_exits_for_an_error_and_uses_the_registered_renderer() {
    let console = TestConsole::capture();
    JSON_FLAG.store(true, Ordering::SeqCst);
    let old_renderer = ERROR_FMT_FUNC.read().clone();
    register_error(Arc::new(|message, error, json| format!("{json}: {message}: {error}")));
    fatal_if(None::<&Error>, "ignored", &[]);
    fatal_if(Some(&anyhow::anyhow!("disk failure")), "opening %s", &[&"log"]);
    register_error(old_renderer);

    let entries = console.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].message, "true: opening log: disk failure");
    assert_eq!(*console.exits.lock(), [1]);
}

// The exit callback a real process starts with is the one EXIT_FUNC holds at startup, so a fatal log ends the
// process. The child re-runs this test binary with the crate globals untouched and its console output pointed at
// a file, which survives the exit; the parent reads that banner and the exit code the process delivered.
#[test]
fn the_default_exit_callback_ends_a_real_process_after_printing_the_fatal_banner() {
    const CHILD: &str = "S3LITE_LOGGER_DEFAULT_EXIT_CHILD";
    const BANNER_PATH: &str = "S3LITE_LOGGER_DEFAULT_EXIT_BANNER";

    if std::env::var_os(CHILD).is_some() {
        // Nothing in this process replaces EXIT_FUNC: the fatal log runs the callback the crate registers.
        let banner = std::env::var(BANNER_PATH).expect("the parent names the banner file");
        *OUTPUT.lock() = Box::new(std::fs::File::create(banner).expect("the banner file is writable"));
        log_fatal(Some(&anyhow::anyhow!("the queue is gone")), "cannot continue", &[]);
        panic!("the default exit callback let the process continue");
    }

    let directory = std::env::temp_dir().join(format!("s3lite-logger-default-exit-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).expect("a scratch directory for the banner of the child");
    let banner = directory.join("fatal.log");
    let reply = std::process::Command::new(std::env::current_exe().expect("the path of this test binary"))
        .arg("the_default_exit_callback_ends_a_real_process_after_printing_the_fatal_banner")
        .env(CHILD, "1")
        .env(BANNER_PATH, &banner)
        .output()
        .expect("the child test binary runs");
    let printed = std::fs::read_to_string(&banner).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&directory);

    assert_eq!(reply.status.code(), Some(1), "a fatal log must end the process with the code the console hands the exit callback; the child printed {printed:?} and said {}", String::from_utf8_lossy(&reply.stderr));
    assert!(printed.contains("FATAL"), "the banner is printed before the process exits: {printed:?}");
    assert!(printed.contains("msg: cannot continue"), "the message reaches the banner: {printed:?}");
    assert!(printed.contains("err:the queue is gone"), "the error reaches the banner: {printed:?}");
}
