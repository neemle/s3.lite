//! `LogOnceIf` / `LogOnceConsoleIf`: one log line per (id, error) until the error text changes.
use crate::common::{ctx, env, system, MemSink};
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger};

#[test]
fn the_same_error_under_the_same_id_is_logged_once() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    for _ in 0..5 {
        logger::log_once_if(&ctx(), "notify", anyhow!("target down"), "notify-1", &[]);
    }
    assert_eq!(sink.logs.lock().len(), 1);
    assert_eq!(logger::LOG_ONCE.id_map.lock()["notify-1"], "target down", "the first error is the recorded one");
}

#[test]
fn a_changed_error_text_or_another_id_logs_again() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_once_if(&ctx(), "s", anyhow!("a"), "id", &[]);
    logger::log_once_if(&ctx(), "s", anyhow!("b"), "id", &[]);
    logger::log_once_if(&ctx(), "s", anyhow!("b"), "other", &[]);
    logger::log_once_if(&ctx(), "s", anyhow!("b"), "other", &[]);
    assert_eq!(sink.logs.lock().len(), 3);
}

#[test]
fn no_error_and_ignored_errors_are_not_recorded() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    logger::log_once_if(&ctx(), "s", None::<&anyhow::Error>, "id", &[]);
    logger::log_once_if(&ctx(), "s", anyhow!("context canceled"), "id", &[]);
    assert!(sink.logs.lock().is_empty());
    assert!(logger::LOG_ONCE.id_map.lock().is_empty());
}

#[test]
fn the_console_variant_only_reaches_the_console_target() {
    let _e = env();
    let sys = MemSink::http("h1");
    let console = MemSink::console();
    system(&[&sys]);
    *logger::CONSOLE_TGT.write() = Some(console.clone());
    logger::log_once_console_if(&ctx(), "s", anyhow!("x"), "id", &[]);
    logger::log_once_console_if(&ctx(), "s", anyhow!("x"), "id", &[]);
    assert!(sys.logs.lock().is_empty());
    assert_eq!(console.logs.lock().len(), 1);
}

#[test]
fn the_dedup_key_is_the_leaf_error_within_three_levels() {
    // chain: top -> mid -> leaf. Go's unwrapErrs only reaches the leaf when the chain is longer than the depth limit;
    // a chain that ends sooner is keyed by the top error itself (kept as ported).
    let short = anyhow!("leaf").context("mid").context("top");
    assert_eq!(logger::unwrap_errs(&short), "top");
    let plain = anyhow!("only");
    assert_eq!(logger::unwrap_errs(&plain), "only");
    let long = anyhow!("c").context("b").context("a").context("top");
    assert_eq!(logger::unwrap_errs(&long), "b", "recursion stops at unwrapErrsDepth");
    assert_eq!(logger::UNWRAP_ERRS_DEPTH, 3);
}

#[test]
fn errors_that_differ_only_above_the_leaf_count_as_the_same_error() {
    let _e = env();
    let sink = MemSink::http("h1");
    system(&[&sink]);
    let long1 = anyhow!("c").context("b").context("a").context("top-one");
    let long2 = anyhow!("c").context("b").context("a").context("top-two");
    logger::log_once_if(&ctx(), "s", &long1, "id", &[]);
    logger::log_once_if(&ctx(), "s", &long2, "id", &[]);
    assert_eq!(sink.logs.lock().len(), 1);
}

#[test]
fn the_map_clears_itself_every_interval_and_its_thread_ends_with_the_last_handle() {
    use s3lite_logger::internal::logger::LogOnceType;
    let (once, cleanup) = LogOnceType::start(std::time::Duration::from_millis(5));
    once.id_map.lock().insert("id".to_string(), "error".to_string());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !once.id_map.lock().is_empty() {
        assert!(std::time::Instant::now() < deadline, "the map was not cleared");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    drop(once);
    cleanup.join().unwrap();
}

#[test]
fn the_console_variant_ignores_no_error_and_ignored_errors_and_needs_a_console_target() {
    let _e = env();
    let console = MemSink::console();
    *logger::CONSOLE_TGT.write() = Some(console.clone());
    logger::log_once_console_if(&ctx(), "s", None::<&anyhow::Error>, "id", &[]);
    logger::log_once_console_if(&ctx(), "s", anyhow!("http: Server closed"), "id", &[]);
    assert!(console.logs.lock().is_empty());
    assert!(logger::LOG_ONCE.id_map.lock().is_empty());
    *logger::CONSOLE_TGT.write() = None;
    logger::log_once_console_if(&ctx(), "s", anyhow!("nobody listens"), "id", &[]);
    assert_eq!(logger::LOG_ONCE.id_map.lock().len(), 1, "the error is recorded even though no console target prints it");
}
