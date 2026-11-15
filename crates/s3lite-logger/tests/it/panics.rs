//! Panic paths: a target, hook, writer or exit callback that panics reaches the caller (like in Go) but never leaves
//! the logger's shared state poisoned or locked.
use crate::common::{audit_targets, ctx, env, system, MemSink, Mode};
use anyhow::anyhow;
use s3lite_logger::internal::logger::{self as logger, HttpHooks};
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
    let r = catch_panic(|| logger::LogIf(&ctx(), "s", anyhow!("boom"), &[]));
    assert_eq!(r.unwrap_err(), "sink bad exploded");
    // not poisoned: registry reads and writes work, and a replacement target gets the next entry
    assert_eq!(logger::SystemTargets().len(), 1);
    let good = MemSink::http("good");
    system(&[&good]);
    logger::LogIf(&ctx(), "s", anyhow!("again"), &[]);
    assert_eq!(good.logs.lock().len(), 1);
}

#[test]
fn a_panicking_target_that_recovers_is_used_again() {
    let _e = env();
    let t = MemSink::http("flaky");
    system(&[&t]);
    t.set_mode(Mode::Panic);
    assert!(catch_panic(|| logger::LogIf(&ctx(), "s", anyhow!("1"), &[])).is_err());
    t.set_mode(Mode::Ok);
    logger::LogIf(&ctx(), "s", anyhow!("2"), &[]);
    assert_eq!(t.messages().len(), 1);
    assert!(t.messages()[0].contains('2'));
}

#[test]
fn a_panic_in_an_earlier_target_skips_the_later_ones_for_that_entry_only() {
    let _e = env();
    let bad = MemSink::http("bad");
    let later = MemSink::http("later");
    system(&[&bad, &later]);
    bad.set_mode(Mode::Panic);
    assert!(catch_panic(|| logger::Event(&ctx(), "s", "first", &[])).is_err());
    assert!(later.logs.lock().is_empty(), "delivery stops at the panicking target (as in Go)");
    bad.set_mode(Mode::Ok);
    logger::Event(&ctx(), "s", "second", &[]);
    assert_eq!(later.logs.lock().len(), 1);
}

#[test]
fn a_panicking_audit_target_does_not_poison_the_audit_registry() {
    let _e = env();
    let bad = MemSink::http("audit");
    bad.set_mode(Mode::Panic);
    audit_targets(&[&bad]);
    let r = catch_panic(|| logger::AuditLog(&ctx(), None, None, HashMap::new(), &[]));
    assert_eq!(r.unwrap_err(), "sink audit exploded");
    bad.set_mode(Mode::Ok);
    logger::AuditLog(&ctx(), None, None, HashMap::new(), &[]);
    assert_eq!(bad.audits.lock().len(), 1);
}

#[tokio::test]
async fn a_target_whose_init_panics_does_not_block_later_registrations() {
    let _e = env();
    let bad = MemSink::http("bad");
    bad.init_panics.store(true, Ordering::SeqCst);
    let b2 = bad.clone();
    let joined = tokio::spawn(async move { logger::AddSystemTarget(&ctx(), b2 as Arc<dyn logger::LogSink>).await }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(logger::SystemTargets().is_empty(), "the target that panicked while initializing is not registered");
    let good = MemSink::http("good");
    logger::AddSystemTarget(&ctx(), good.clone() as Arc<dyn logger::LogSink>).await.unwrap();
    assert_eq!(logger::SystemTargets().len(), 1, "the init lock was released by the unwind");
}

#[test]
fn panicking_hooks_reach_the_caller_and_do_not_hold_the_hook_lock() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks { DeploymentID: || panic!("hook down"), ServerVersion: String::new, SourceIP: |_| panic!("ip down"), Response: |_| panic!("resp down") });
    assert_eq!(catch_panic(logger::DeploymentID).unwrap_err(), "hook down");
    let sink = MemSink::http("h");
    system(&[&sink]);
    assert_eq!(catch_panic(|| logger::LogIf(&ctx(), "s", anyhow!("x"), &[])).unwrap_err(), "hook down");
    // replacing the hooks afterwards works (the lock was released)
    logger::SetHttpHooks(HttpHooks { DeploymentID: || "ok".into(), ServerVersion: String::new, SourceIP: |_| String::new(), Response: |_| None });
    assert_eq!(logger::DeploymentID(), "ok");
}

struct PanicWriter(Arc<std::sync::atomic::AtomicBool>);

impl Write for PanicWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.load(Ordering::SeqCst) {
            panic!("writer failed");
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_panicking_output_writer_does_not_poison_the_console_output() {
    let e = env();
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
    *logger::Output.lock() = Box::new(PanicWriter(armed.clone()));
    assert_eq!(catch_panic(|| logger::Info("a", &[])).unwrap_err(), "writer failed");
    armed.store(false, Ordering::SeqCst);
    *logger::Output.lock() = Box::new(e.out.clone());
    logger::Info("b", &[]);
    assert_eq!(e.out.text(), "INFO: b\n");
}

#[test]
fn a_panicking_exit_function_leaves_the_message_printed_and_the_logger_usable() {
    let e = env();
    *logger::ExitFunc.write() = Arc::new(|_| panic!("exit refused"));
    let r = catch_panic(|| logger::Fatal(anyhow!("bad"), "stop", &[]));
    assert_eq!(r.unwrap_err(), "exit refused");
    assert!(e.out.text().contains("FATAL"));
    logger::Info("still works", &[]);
    assert!(e.out.text().contains("INFO: still works"));
}

#[test]
fn a_panicking_error_renderer_does_not_poison_the_renderer_registration() {
    let e = env();
    logger::RegisterError(Arc::new(|_, _, _| panic!("render failed")));
    assert_eq!(catch_panic(|| logger::Fatal(anyhow!("x"), "m", &[])).unwrap_err(), "render failed");
    logger::RegisterError(Arc::new(|i, er, _| format!("{i}/{er}")));
    logger::Fatal(anyhow!("x"), "m", &[]);
    assert!(e.out.text().contains("m/x"), "{}", e.out.text());
    logger::RegisterError(Arc::new(|intro, err, _| format!("msg: {}\n err:{}", intro, err)));
}
