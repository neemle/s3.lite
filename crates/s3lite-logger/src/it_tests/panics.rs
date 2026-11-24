//! Panic paths: a target, hook, writer or exit callback that panics reaches the caller (like in Go) but never leaves
//! the logger's shared state poisoned or locked.
use crate::it_tests::common::{audit_targets, ctx, env, system, MemSink, Mode};
use anyhow::anyhow;
use crate::internal::logger::{self as logger, HttpHooks};
use s3lite_testkit::catch_panic;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[test]
fn a_panicking_target_surfaces_to_the_caller_and_the_registry_stays_usable() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.set_mode(Mode::Panic);
    system(&[&bad]);
    let caught = catch_panic(|| logger::log_if(&ctx(), "s", anyhow!("boom"), &[]));
    assert_eq!(caught.unwrap_err(), "sink bad exploded");
    // not poisoned: registry reads and writes work, and a replacement target gets the next entry
    assert_eq!(logger::system_targets().len(), 1);
    let good = MemSink::http("good");
    system(&[&good]);
    logger::log_if(&ctx(), "s", anyhow!("again"), &[]);
    assert_eq!(good.logs.lock().len(), 1);
}

#[test]
fn a_panicking_target_that_recovers_is_used_again() {
    let _e = env();
    let mem_sink = MemSink::http("flaky");
    system(&[&mem_sink]);
    mem_sink.set_mode(Mode::Panic);
    assert!(catch_panic(|| logger::log_if(&ctx(), "s", anyhow!("1"), &[])).is_err());
    mem_sink.set_mode(Mode::Ok);
    logger::log_if(&ctx(), "s", anyhow!("2"), &[]);
    assert_eq!(mem_sink.messages().len(), 1);
    assert!(mem_sink.messages()[0].contains('2'));
}

#[test]
fn a_panic_in_an_earlier_target_skips_the_later_ones_for_that_entry_only() {
    let _e = env();
    let bad = MemSink::http("bad");
    let later = MemSink::http("later");
    system(&[&bad, &later]);
    bad.set_mode(Mode::Panic);
    assert!(catch_panic(|| logger::event(&ctx(), "s", "first", &[])).is_err());
    assert!(later.logs.lock().is_empty(), "delivery stops at the panicking target (as in Go)");
    bad.set_mode(Mode::Ok);
    logger::event(&ctx(), "s", "second", &[]);
    assert_eq!(later.logs.lock().len(), 1);
}

#[test]
fn a_panicking_audit_target_does_not_poison_the_audit_registry() {
    let _e = env();
    let bad = MemSink::http("audit");
    bad.set_mode(Mode::Panic);
    audit_targets(&[&bad]);
    let caught = catch_panic(|| logger::audit_log_with(&ctx(), None, (HashMap::new(), &[]), None));
    assert_eq!(caught.unwrap_err(), "sink audit exploded");
    bad.set_mode(Mode::Ok);
    logger::audit_log_with(&ctx(), None, (HashMap::new(), &[]), None);
    assert_eq!(bad.audits.lock().len(), 1);
}

#[tokio::test]
async fn a_target_whose_init_panics_does_not_block_later_registrations() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.init_panics.store(true, Ordering::SeqCst);
    let b2 = bad.clone();
    let joined = tokio::spawn(async move { logger::add_system_target(&ctx(), b2 as Arc<dyn logger::LogSink>).await }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(logger::system_targets().is_empty(), "the target that panicked while initializing is not registered");
    let good = MemSink::http("good");
    logger::add_system_target(&ctx(), good.clone() as Arc<dyn logger::LogSink>).await.unwrap();
    assert_eq!(logger::system_targets().len(), 1, "the init lock was released by the unwind");
}

#[test]
fn panicking_hooks_reach_the_caller_and_do_not_hold_the_hook_lock() {
    let _e = env();
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(|| -> String { panic!("hook down") }), server_version: std::sync::Arc::new(String::new) });
    assert_eq!(catch_panic(logger::deployment_id).unwrap_err(), "hook down");
    let sink = MemSink::http("h");
    system(&[&sink]);
    assert_eq!(catch_panic(|| logger::log_if(&ctx(), "s", anyhow!("x"), &[])).unwrap_err(), "hook down");
    // replacing the hooks afterwards works (the lock was released)
    logger::set_http_hooks(HttpHooks { deployment_id: std::sync::Arc::new(|| String::from("ok")), server_version: std::sync::Arc::new(String::new) });
    assert_eq!(logger::deployment_id(), "ok");
}

struct PanicWriter(Arc<std::sync::atomic::AtomicBool>);

impl Write for PanicWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.load(Ordering::SeqCst) {
            panic!("writer failed");
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_panicking_output_writer_does_not_poison_the_console_output() {
    let test_env = env();
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
    *logger::OUTPUT.lock() = Box::new(PanicWriter(armed.clone()));
    assert_eq!(catch_panic(|| logger::info("a", &[])).unwrap_err(), "writer failed");
    armed.store(false, Ordering::SeqCst);
    *logger::OUTPUT.lock() = Box::new(test_env.out.clone());
    logger::info("b", &[]);
    assert_eq!(test_env.out.text(), "INFO: b\n");
}

#[test]
fn a_panicking_exit_function_leaves_the_message_printed_and_the_logger_usable() {
    let test_env = env();
    *logger::EXIT_FUNC.write() = Arc::new(|_| panic!("exit refused"));
    let caught = catch_panic(|| logger::log_fatal(anyhow!("bad"), "stop", &[]));
    assert_eq!(caught.unwrap_err(), "exit refused");
    assert!(test_env.out.text().contains("FATAL"));
    logger::info("still works", &[]);
    assert!(test_env.out.text().contains("INFO: still works"));
}

#[test]
fn a_panicking_error_renderer_does_not_poison_the_renderer_registration() {
    let test_env = env();
    logger::register_error(Arc::new(|_, _, _| panic!("render failed")));
    assert_eq!(catch_panic(|| logger::log_fatal(anyhow!("x"), "m", &[])).unwrap_err(), "render failed");
    logger::register_error(Arc::new(|i, er, _| format!("{i}/{er}")));
    logger::log_fatal(anyhow!("x"), "m", &[]);
    assert!(test_env.out.text().contains("m/x"), "{}", test_env.out.text());
    logger::register_error(Arc::new(|intro, error, _| format!("msg: {intro}\n err:{error}")));
}
