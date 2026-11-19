//! A host handed to the engine functions is the host that answers: nothing is installed process-wide, so two hosts can
//! live side by side in one binary (the old `set_env` kept the first one and refused every later install).
use s3lite_erasure::cmd::init_storage_disks_with_errors;
use s3lite_erasure::env::{StorageOpts, DefaultEngineHost, EngineHost};
use s3lite_ports::cmd::StorageAPI;
use s3lite_types::cmd::{Endpoint, Endpoints, new_endpoint};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Refuses every drive with its own name and counts the calls.
struct Named {
    name: &'static str,
    opened: AtomicUsize,
}

impl EngineHost for Named {
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }
    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::anyhow!("{} saw {} cleanUp={}", self.name, endpoint.string(), options.clean_up))
    }
}

fn endpoints(n: usize) -> Endpoints {
    let eps = (0..n).map(|i| new_endpoint(&format!("/tmp/s3lite-er-host-{i}")).unwrap()).collect::<Vec<_>>();
    Endpoints(eps)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_drive_factory_is_the_host_that_was_passed() {
    let (named, other_named) = (Named { name: "first", opened: AtomicUsize::new(0) }, Named { name: "second", opened: AtomicUsize::new(0) });
    let eps = endpoints(3);
    let options = StorageOpts { clean_up: true, health_check: false };

    let (disks, errs) = init_storage_disks_with_errors(&eps, options.clone(), &named).await;
    assert!(disks.iter().all(std::option::Option::is_none));
    assert!(errs.iter().all(|entry| entry.as_ref().unwrap().to_string().starts_with("first saw ")), "{errs:?}");
    assert!(errs[2].as_ref().unwrap().to_string().ends_with("s3lite-er-host-2 cleanUp=true"));
    assert_eq!(named.opened.load(Ordering::SeqCst), 3);

    // a second host in the same process answers for itself
    let (_, errs) = init_storage_disks_with_errors(&eps, options, &other_named).await;
    assert!(errs[0].as_ref().unwrap().to_string().starts_with("second saw "));
    assert_eq!((named.opened.load(Ordering::SeqCst), other_named.opened.load(Ordering::SeqCst)), (3, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_default_host_opens_no_drive() {
    let (disks, errs) = init_storage_disks_with_errors(&endpoints(2), StorageOpts::default(), &DefaultEngineHost).await;
    assert!(disks.iter().all(std::option::Option::is_none));
    assert!(errs.iter().all(|entry| entry.as_ref().unwrap().to_string().contains("not installed")));
}

#[test]
fn a_custom_host_overrides_only_what_it_implements() {
    let host = Named { name: "n", opened: AtomicUsize::new(0) };
    assert_eq!(host.drive_max_timeout(), Duration::from_secs(7));
    assert!(DefaultEngineHost.drive_max_timeout() > Duration::ZERO);
    // the rename is not overridden: the plain filesystem default
    let directory = std::env::temp_dir().join(format!("s3lite-er-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("a"), b"x").unwrap();
    host.rename_all(directory.join("a").to_str().unwrap(), directory.join("sub/b").to_str().unwrap(), directory.to_str().unwrap()).unwrap();
    assert_eq!(std::fs::read(directory.join("sub/b")).unwrap(), b"x");
    let _ = std::fs::remove_dir_all(&directory);
}
