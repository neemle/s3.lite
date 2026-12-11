use super::*;

pub(super) fn sweeper_for_test(status: &str) -> crate::ObjSweeper {
    let mut sweeper = crate::new_obj_sweeper("bucket", "object");
    sweeper.set_transition_state(s3lite_types::cmd::TransitionedObject {
        name: "remote-name".to_string(),
        version_id: "remote-version".to_string(),
        tier: "COLD".to_string(),
        status: status.to_string(),
        ..Default::default()
    });
    sweeper
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DriverCall {
    List,
    Put,
    Get,
    Remove,
}

struct UnavailableDriver {
    fail_on: DriverCall,
    calls: Mutex<Vec<DriverCall>>,
}

impl UnavailableDriver {
    fn record(&self, call: DriverCall) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(call);
        if call == self.fail_on {
            anyhow::bail!("tier operation {call:?} unavailable");
        }
        Ok(())
    }
}

#[async_trait]
impl WarmBackend for UnavailableDriver {
    async fn put(
        &self,
        object: &str,
        mut reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        _length: i64,
    ) -> anyhow::Result<s3lite_ports::cmd::RemoteVersionID> {
        assert_eq!(object, "probeobject");
        let mut payload = Vec::new();
        reader.read_to_end(&mut payload).await?;
        assert_eq!(payload, b"s3.lite!");
        self.record(DriverCall::Put)?;
        Ok(s3lite_ports::cmd::RemoteVersionID("probe-version".into()))
    }

    async fn put_with_meta(
        &self,
        _object: &str,
        _reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        _length: i64,
        _metadata: std::collections::HashMap<String, String>,
    ) -> anyhow::Result<s3lite_ports::cmd::RemoteVersionID> {
        panic!("the probe writes using the ordinary put method")
    }

    async fn get_value(
        &self,
        object: &str,
        version: s3lite_ports::cmd::RemoteVersionID,
        _options: s3lite_ports::cmd::WarmBackendGetOpts,
    ) -> anyhow::Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        assert_eq!(object, "probeobject");
        assert!(version.0.is_empty());
        self.record(DriverCall::Get)?;
        Ok(Box::new(Cursor::new(b"s3.lite!")))
    }

    async fn remove_entries(&self, object: &str, version: s3lite_ports::cmd::RemoteVersionID) -> anyhow::Result<()> {
        assert_eq!(object, "probeobject");
        assert_eq!(version.0, "probe-version");
        self.record(DriverCall::Remove)
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        self.record(DriverCall::List)?;
        Ok(false)
    }
}

fn install_faulting_driver(manager: &crate::TierConfigMgr, fail_on: DriverCall) -> Arc<UnavailableDriver> {
    let driver = Arc::new(UnavailableDriver {
        fail_on,
        calls: Mutex::new(Vec::new()),
    });
    manager.tiers.write().insert("COLD".into(), s3_tier("COLD"));
    manager.drivercache.write().insert("COLD".into(), driver.clone());
    driver
}

#[tokio::test]
async fn a_listing_failure_keeps_the_cached_tier_until_forced_removal() {
    let manager = config_manager();
    let driver = install_faulting_driver(&manager, DriverCall::List);
    let expected: Arc<dyn WarmBackend> = driver.clone();
    let saved = manager.bytes().unwrap();
    let ctx = Ctx::background();
    let error = manager.remove_entries(&ctx, "COLD", false).await.unwrap_err();
    assert_eq!(error.to_string(), "tier operation List unavailable");
    assert_eq!(manager.bytes().unwrap(), saved);
    assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
    assert_eq!(*driver.calls.lock().unwrap(), [DriverCall::List]);

    manager.remove_entries(&ctx, "COLD", true).await.unwrap();
    assert!(manager.empty());
    assert!(manager.drivercache.read().is_empty());
    assert_eq!(*driver.calls.lock().unwrap(), [DriverCall::List]);
}

#[tokio::test]
async fn verification_reports_the_failed_probe_step_and_preserves_the_cached_driver() {
    use s3lite_ports::cmd::{TIER_DELETE, TIER_GET, TIER_PUT, TierPermErr};

    let ctx = Ctx::background();
    for (step, op, calls) in [
        (DriverCall::Put, TIER_PUT, &[DriverCall::Put][..]),
        (
            DriverCall::Get,
            TIER_GET,
            &[DriverCall::Put, DriverCall::Get, DriverCall::Remove],
        ),
        (
            DriverCall::Remove,
            TIER_DELETE,
            &[DriverCall::Put, DriverCall::Get, DriverCall::Remove],
        ),
    ] {
        let manager = config_manager();
        let driver = install_faulting_driver(&manager, step);
        let expected: Arc<dyn WarmBackend> = driver.clone();
        let saved = manager.bytes().unwrap();
        let error = manager.verify(&ctx, "COLD").await.unwrap_err();
        let problem = error.downcast_ref::<TierPermErr>().unwrap();
        assert_eq!(problem.op, op);
        assert_eq!(problem.err.to_string(), format!("tier operation {step:?} unavailable"));
        assert_eq!(driver.calls.lock().unwrap().as_slice(), calls);
        assert_eq!(manager.bytes().unwrap(), saved);
        assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
    }
}

#[tokio::test]
async fn initialize_with_an_invalid_config_keeps_the_last_good_tier_and_refresh_stamp() {
    use tier_config_layer_fixture::ConfigLayer;

    let manager = Arc::new(config_manager());
    let expected: Arc<dyn WarmBackend> = install_faulting_driver(&manager, DriverCall::List);
    let before = manager.bytes().unwrap();
    let last_refresh = Timestamp::from_secs_nanos(1_700_000_000, 7);
    *manager.last_refreshed_at.write() = last_refresh;
    let invalid = ConfigLayer(TierConfigStore::read_only(
        SysDirs::standard(),
        Some(vec![1, 0, 7, 0, 0x80]),
    ));
    let ctx = Ctx::background();
    let error = manager.clone().initialize(&ctx, Arc::new(invalid)).await.unwrap_err();
    assert_eq!(error.to_string(), "tierConfigInit: unknown version: 7");
    assert_eq!(manager.refreshed_at(), last_refresh);
    assert_eq!(manager.bytes().unwrap(), before);
    assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
}
