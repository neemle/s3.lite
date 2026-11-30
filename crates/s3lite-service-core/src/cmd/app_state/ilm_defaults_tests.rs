use super::*;

#[test]
fn lifecycle_workers_and_restore_recovery_start_with_independent_defaults() {
    let app = AppState::new();
    let ilm = &app.ilm;
    assert_eq!(ilm.ilm_config.get_expiration_workers(), 100);
    assert_eq!(ilm.ilm_config.get_transition_workers(), 100);
    assert_eq!(ilm.restore_lock_timeout.read().timeout(), Duration::from_secs(5 * 60));
    assert_eq!(*ilm.restore_recovery_delays.read(), *RESTORE_RECOVERY_DELAYS);
    assert_eq!(*ilm.restore_publication_delays.read(), *RESTORE_PUBLICATION_DELAYS);
    assert_eq!(*ilm.restore_cleanup_timeout.read(), RESTORE_CLEANUP_TIMEOUT);
    let other = AppState::new();
    assert!(!ilm.restore_shutdown.is_cancelled());
    ilm.restore_shutdown.cancel();
    assert!(!other.ilm.restore_shutdown.is_cancelled());

    let reason = ILM_INCOMPLETE_REASONS[0];
    ilm.ilm_incomplete.add(reason);
    assert_eq!(ilm.ilm_incomplete.snapshot()[reason], 1);
    assert_eq!(AppState::new().ilm.ilm_incomplete.snapshot()[reason], 0);
}

#[tokio::test]
async fn native_restore_is_available_when_this_node_has_no_remote_peers() {
    let app = AppState::new();
    let ctx = Ctx::background();

    assert!(notification_restore_peers(&app.notify).is_empty());
    native_restore_available(&app.ilm, &app.notify, &ctx).await.unwrap();

    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    assert!(notification_restore_peers(&app.notify).is_empty());
    native_restore_available(&app.ilm, &app.notify, &ctx).await.unwrap();
}
