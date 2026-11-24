use s3lite_services::cmd::*;
use crate::tier_bed::TierBed;
use s3lite_ports::cmd::ObjectOptions;
use crate::tier_manager::remote_tier::store_config_object;

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_configuration_object_is_reported_and_keeps_the_tiers() {
    let bed = TierBed::start("tiers-damaged").await;
    bed.add_s3_tier("COLD").await;
    let cases: [(&str, Vec<u8>, &str); 4] = [
        ("too short", vec![1, 0, 2], "no data"),
        ("unknown format", vec![9, 0, 2, 0, 0x81, 0xa5], "unknown format"),
        ("unknown version", vec![1, 0, 7, 0, 0x80], "unknown version"),
        ("broken body", vec![1, 0, 2, 0, 0x91, 0x01], ""),
    ];
    for (label, bytes, wanted) in cases {
        store_config_object(&bed, &bytes).await;
        let error = bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap_err();
        assert!(error.to_string().contains(wanted), "{label}: {error:#}");
        assert_eq!(bed.manager().list_tiers().len(), 1, "{label}: the tiers in memory are kept");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_one_configuration_object_loads() {
    let bed = TierBed::start("tiers-v1").await;
    bed.add_s3_tier("COLD").await;
    let mut bytes = bed.manager().bytes().unwrap();
    bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
    store_config_object(&bed, &bytes).await;
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

fn install_kms(bed: &TierBed) {
    let key = [7u8; 32];
    let kms = s3lite_services::internal::kms::new_builtin("tier-test-key", &key).expect("kms");
    *bed.server.app.cells.cfg.kms.write() = Some(std::sync::Arc::from(kms));
}

#[tokio::test(flavor = "multi_thread")]
async fn with_a_kms_the_configuration_is_stored_encrypted_and_read_back() {
    let bed = TierBed::start("tiers-kms").await;
    install_kms(&bed);
    bed.add_s3_tier("COLD").await;
    bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    let stored = bed.server.objects().sys_dirs().meta().to_string();
    let info = bed.server.objects().get_object_info(&bed.ctx(), &stored, "config/tier-config.bin", ObjectOptions::default()).await.unwrap();
    assert!(info.user_defined.keys().any(|key| key.to_lowercase().contains("sealed")), "{:?}", info.user_defined);
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    bed.manager().reload(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    assert_eq!(bed.manager().list_tiers().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kms_that_cannot_make_a_key_keeps_the_configuration_from_being_saved() {
    let bed = TierBed::start("tiers-kms-down").await;
    let (kms, faults) = s3lite_testkit::kms_faults::faulty_kms("tier-test-key").unwrap();
    *bed.server.app.cells.cfg.kms.write() = Some(kms);
    bed.add_s3_tier("COLD").await;
    s3lite_testkit::kms_faults::KmsFaults::set(&faults.generate_key, true);
    let error = bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap_err();
    assert!(format!("{error:#}").contains("kms fault"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_refresh_loop_reloads_until_it_is_stopped() {
    let bed = TierBed::start("tiers-refresh").await;
    bed.add_s3_tier("COLD").await;
    bed.manager().save(&bed.ctx(), &*bed.server.objects()).await.unwrap();
    bed.manager().remove_entries(&bed.ctx(), "COLD", true).await.unwrap();
    let ctx = bed.ctx();
    let objects = bed.server.objects();
    let schedule = RefreshSchedule { period: std::time::Duration::from_millis(50), jitter: std::time::Duration::from_millis(5) };
    let manager = bed.manager();
    let refresh = manager.refresh_tier_config(&ctx, &*objects, schedule);
    let stopper = async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(bed.manager().list_tiers().len(), 1, "the loop brought the tier back");
        store_config_object(&bed, b"broken").await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(bed.manager().list_tiers().len(), 1, "a failed reload keeps the tiers");
        ctx.cancel();
    };
    tokio::time::timeout(std::time::Duration::from_secs(20), async { tokio::join!(refresh, stopper) }).await.expect("the loop ends when its context is cancelled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_distributed_node_refreshes_its_tiers_in_the_background() {
    let bed = TierBed::start("tiers-initialize").await;
    bed.server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let ctx = bed.ctx();
    let manager = std::sync::Arc::new(new_tier_config_mgr(&bed.server.app.repl, bed.server.app.host_ports()));
    manager.clone().initialize(&ctx, bed.server.objects()).await.unwrap();
    assert!(manager.empty());
    ctx.cancel();
}
