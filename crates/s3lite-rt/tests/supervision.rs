//! A background loop that panics is started again, later each time, and each panic is logged.

use std::panic::panic_any;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use s3lite_rt::supervisor::{note_panic_backtrace, set_log_sink, spawn_supervised};
use tokio_util::sync::CancellationToken;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn keep(line: &str) {
    LINES.lock().expect("the lines").push(line.to_string());
}

/// The first line of every report about the loop.
fn reports(name: &str) -> Vec<String> {
    let lines = LINES.lock().expect("the lines");
    let named = lines.iter().filter(|line| line.contains(&format!("`{name}`")));
    named
        .filter_map(|line| line.lines().next())
        .map(str::to_string)
        .collect()
}

fn report(name: &str, text: &str, restart: u8, delay: &str) -> String {
    format!("background loop `{name}` panicked: {text} (restart #{restart} in {delay})")
}

/// Panics on each of the first runs in its own way, then ends.
async fn run(number: usize) {
    match number {
        0 => {
            note_panic_backtrace("the noted stack".to_string());
            panic!("a text");
        }
        1 => panic!("run {number}"),
        2 => panic_any(7_u8),
        3 => {
            // long enough to count as healthy: the delay starts over
            tokio::time::sleep(Duration::from_secs(301)).await;
            panic!("late");
        }
        _ => {}
    }
}

#[tokio::test(start_paused = true)]
async fn a_panicking_loop_is_restarted_until_it_ends() {
    set_log_sink(keep);
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let handle = spawn_supervised("flaky", CancellationToken::new(), move || {
        run(counted.fetch_add(1, Ordering::SeqCst))
    });
    handle.await.expect("the loop ends");
    assert_eq!(runs.load(Ordering::SeqCst), 5);
    let expected = [
        report("flaky", "a text", 1, "1s"),
        report("flaky", "run 1", 2, "2s"),
        report("flaky", "non-string panic payload", 3, "4s"),
        report("flaky", "late", 4, "1s"),
    ];
    assert_eq!(reports("flaky"), expected);
    let lines = LINES.lock().expect("the lines");
    assert!(
        lines.iter().any(|line| line.ends_with("stack:\nthe noted stack")),
        "{lines:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_loop_is_not_restarted() {
    set_log_sink(keep);
    let token = CancellationToken::new();
    token.cancel();
    let handle = spawn_supervised("cancelled", token, || async { panic!("once") });
    handle.await.expect("the supervision ends");
    assert_eq!(reports("cancelled"), [report("cancelled", "once", 1, "1s")]);
}
