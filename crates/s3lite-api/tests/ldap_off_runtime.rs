//! A slow LDAP directory must not stall the async runtime (DOS-85, port-only defect next to upstream #23): the STS
//! `AssumeRoleWithLDAPIdentity` bind and the admin user lookups run through `ldapOffRuntime`, which moves the blocking
//! exchange to the blocking pool. A probe task on the same two-worker runtime keeps ticking while many slow binds run.
use parking_lot::RwLock;
use s3lite_api::cmd::ldapOffRuntime;
use std::time::{Duration, Instant};

const SLOW_BIND: Duration = Duration::from_millis(400);
const BINDS: usize = 8;

fn directory() -> &'static RwLock<s3lite_api::internal::config::identity::ldap::Config> {
    Box::leak(Box::new(RwLock::new(Default::default())))
}

/// The longest pause between two ticks of a 10 ms probe while `during` runs.
async fn longest_probe_gap(during: impl std::future::Future<Output = ()>) -> Duration {
    let probe = tokio::spawn(async {
        let (mut last, mut worst) = (Instant::now(), Duration::ZERO);
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            worst = worst.max(last.elapsed());
            last = Instant::now();
        }
        worst
    });
    during.await;
    probe.await.expect("probe")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_binds_do_not_stall_other_tasks_of_the_runtime() {
    let cfg = directory();
    let binds = (0..BINDS).map(|_| {
        ldapOffRuntime(cfg, |_c| {
            std::thread::sleep(SLOW_BIND);
            Ok(())
        })
    });
    let gap = longest_probe_gap(async {
        for r in futures::future::join_all(binds).await {
            r.expect("bind");
        }
    })
    .await;
    assert!(gap < Duration::from_millis(200), "the runtime stalled for {gap:?} while {BINDS} binds were in flight");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bind_result_and_the_read_lock_reach_the_closure() {
    let cfg = directory();
    let v = ldapOffRuntime(cfg, |c| Ok(c.Enabled())).await.expect("bind");
    assert!(!v);
    let err = ldapOffRuntime(cfg, |_c| -> anyhow::Result<()> { Err(anyhow::anyhow!("auth failed")) }).await.unwrap_err();
    assert_eq!(err.to_string(), "auth failed");
    let panicked = ldapOffRuntime(cfg, |_c| -> anyhow::Result<()> { panic!("directory driver bug") }).await.unwrap_err();
    assert!(panicked.to_string().contains("LDAP task failed"), "{panicked}");
}

/// Control: the shape of the code before the fix (the blocking bind inline in the async handler) does stall the same
/// runtime for the same probe, so the test above can tell the two apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn control_binding_inline_stalls_the_runtime() {
    let cfg = directory();
    let binds: Vec<_> = (0..BINDS)
        .map(|_| {
            tokio::spawn(async move {
                let _enabled = cfg.read().Enabled();
                std::thread::sleep(SLOW_BIND);
            })
        })
        .collect();
    let gap = longest_probe_gap(async {
        for b in binds {
            b.await.expect("bind");
        }
    })
    .await;
    assert!(gap >= Duration::from_millis(300), "the inline bind should have stalled the runtime, gap {gap:?}");
}
