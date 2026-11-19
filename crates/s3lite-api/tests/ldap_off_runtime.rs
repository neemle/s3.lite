//! A slow LDAP directory must not stall the async runtime (DOS-85, port-only defect next to upstream #23): the STS
//! `AssumeRoleWithLDAPIdentity` bind and the admin user lookups run through `ldapOffRuntime`, which moves the blocking
//! exchange to the blocking pool. A probe task on a two-worker runtime ticks every 10 ms; the tests hold the binds
//! blocked on barriers owned by the test, so what the probe did while they were blocked does not depend on timing:
//! the binds that run inline occupy both workers and the probe cannot tick at all, the binds that run through
//! `ldapOffRuntime` leave the workers free and the probe keeps ticking.
use parking_lot::RwLock;
use s3lite_api::cmd::ldap_off_runtime;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

const WORKERS: usize = 2;
const LIMIT: Duration = Duration::from_secs(60);

type Directory = &'static RwLock<s3lite_api::internal::config::identity::ldap::Config>;

fn directory() -> Directory {
    Box::leak(Box::new(RwLock::new(Default::default())))
}

/// A task that ticks every 10 ms; the count is the number of ticks so far.
fn spawn_probe() -> (Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let ticks = Arc::new(AtomicUsize::new(0));
    let counter = ticks.clone();
    let probe = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(10)).await;
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    (ticks, probe)
}

/// Waits (asynchronously, so the runtime keeps running) until the probe has ticked `at_least` times.
async fn wait_for_ticks(ticks: &AtomicUsize, at_least: usize) {
    let wait = async {
        while ticks.load(Ordering::SeqCst) < at_least {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(LIMIT, wait).await.unwrap_or_else(|_| panic!("the probe did not reach {at_least} ticks"));
}

/// The two barriers of a scenario: `started` opens when every bind (and the test) is inside its blocked section,
/// `release` lets them out.
fn gates(binds: usize) -> (Arc<Barrier>, Arc<Barrier>) {
    (Arc::new(Barrier::new(binds + 1)), Arc::new(Barrier::new(binds + 1)))
}

/// Control: the shape of the code before the fix, the blocking bind inline in the async handler. One bind per worker
/// blocks both workers, so the probe cannot run; the test proves it by counting ticks while they are held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn control_binding_inline_stalls_the_runtime() {
    let (ticks, probe) = spawn_probe();
    wait_for_ticks(&ticks, 1).await;

    let config = directory();
    let (started, release) = gates(WORKERS);
    let binds: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (started, release) = (started.clone(), release.clone());
            tokio::spawn(async move {
                let _enabled = config.read().enabled();
                started.wait();
                release.wait();
            })
        })
        .collect();
    started.wait(); // both workers are now inside a blocking bind
    let held_at = ticks.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(ticks.load(Ordering::SeqCst), held_at, "the probe ticked although both workers were blocked inline");

    release.wait();
    for bind in binds {
        bind.await.expect("bind");
    }
    wait_for_ticks(&ticks, held_at + 1).await; // the runtime is alive again once the binds are done
    probe.abort();
}

/// The fix: the same blocked binds, started through `ldapOffRuntime`, run on the blocking pool; more binds than
/// workers are held at once and the probe keeps ticking while every one of them is blocked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_binds_do_not_stall_other_tasks_of_the_runtime() {
    let (ticks, probe) = spawn_probe();
    wait_for_ticks(&ticks, 1).await;

    let config = directory();
    let binds_in_flight = WORKERS * 2;
    let (started, release) = gates(binds_in_flight);
    let binds: Vec<_> = (0..binds_in_flight)
        .map(|_| {
            let (started, release) = (started.clone(), release.clone());
            tokio::spawn(ldap_off_runtime(config, move |_c| {
                started.wait();
                release.wait();
                Ok(())
            }))
        })
        .collect();
    // The test thread is not a worker: it may block here until every bind is inside its blocked section.
    started.wait();
    let held_at = ticks.load(Ordering::SeqCst);
    wait_for_ticks(&ticks, held_at + 3).await; // the probe ticks while all the binds are blocked

    release.wait();
    for bind in binds {
        bind.await.expect("bind task").expect("bind");
    }
    probe.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bind_result_and_the_read_lock_reach_the_closure() {
    let config = directory();
    let test_ldap_off_runtime = ldap_off_runtime(config, |ldap_config| Ok(ldap_config.enabled())).await.expect("bind");
    assert!(!test_ldap_off_runtime);
    let error = ldap_off_runtime(config, |_c| -> anyhow::Result<()> { Err(anyhow::anyhow!("auth failed")) }).await.unwrap_err();
    assert_eq!(error.to_string(), "auth failed");
    let panicked = ldap_off_runtime(config, |_c| -> anyhow::Result<()> { panic!("directory driver bug") }).await.unwrap_err();
    assert!(panicked.to_string().contains("LDAP task failed"), "{panicked}");
}
