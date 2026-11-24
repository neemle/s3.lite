//! The host bed and the plain-data ports behind it: a bed hands out ports that answer with what the test set, and the
//! configuration views answer through the narrow traits of the API settings.
use crate::{ApiBackgroundSettings, ApiRequestLimits, ApiStorageSettings, HostBed, ThreadRng};
use s3lite_ports::hubs::runtime::{Clock, Rng};
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[test]
fn a_bed_stands_at_a_fixed_instant_and_its_ports_answer_with_the_plain_data() {
    let bed = HostBed::default();
    assert_eq!(bed.clock.now(), Timestamp::from_secs_nanos(86_400, 0));
    assert_eq!(HostBed::at(Timestamp::from_secs_nanos(5, 0)).clock.now(), Timestamp::from_secs_nanos(5, 0));

    bed.tuning.version_unix.store(7, Ordering::SeqCst);
    bed.tuning.fso_sync.store(true, Ordering::SeqCst);
    bed.tuning.root_disk_threshold.store(9, Ordering::SeqCst);
    bed.etcd.bucket_federation.store(true, Ordering::SeqCst);
    bed.etcd.auto_encryption.store(true, Ordering::SeqCst);
    let ports = bed.ports();
    assert_eq!((ports.tuning.version_unix(), ports.tuning.fso_sync(), ports.tuning.root_disk_threshold()), (7, true, 9));
    assert!(ports.etcd.etcd_client().is_none());
    assert!(ports.etcd.bucket_federation() && ports.etcd.auto_encryption());
    drop(ports.etcd.server_config_lock().read());

    assert!(ports.tls.root_cas().is_none() && ports.tls.public_certs().is_empty() && ports.tls.certs_manager().is_none());
    let _ = (ports.dirs.config_dir(), ports.dirs.certs_dir(), ports.dirs.certs_ca_dir());
    let _ = (ports.options.server_ctxt(), ports.options.tcp_options(), ports.options.domain_ips());
    assert!(ports.options.srv_client().is_none() && ports.options.endpoint_errors().lock().is_empty());
}

#[test]
fn the_thread_generator_and_the_seeded_one_are_generators() {
    let first = HostBed::new().rng.next_u64();
    assert_eq!(first, HostBed::new().rng.next_u64(), "the bed always draws the same sequence");
    let _ = ThreadRng.next_u64();
}

#[test]
fn the_api_settings_of_the_bed_are_read_through_the_narrow_traits() {
    let bed = HostBed::new();
    let view = bed.ports().api;
    assert!(view.get_requests_pool().is_none());
    let _: isize = view.get_requests_pool_capacity();
    let _: Duration = view.get_cluster_deadline();
    let _: bool = view.permit_root_access();
    let _ = view.get_cors_allow_origins();
    let _ = (view.get_stale_uploads_cleanup_interval(), view.get_stale_uploads_expiry(), view.get_delete_cleanup_interval());
    let _ = (view.get_transition_workers(), view.get_replication_opts());
    let _ = (view.odirect_enabled(), view.get_list_quorum(), view.is_sync_events_enabled());
    assert_eq!(view.get_object_max_versions(), i64::MAX, "unset means no limit");
}

struct Thing;
crate::impl_hub_any!(Thing);

#[test]
fn a_slot_hands_out_the_concrete_service_it_was_given_and_panics_when_it_has_none() {
    use crate::{HubAny, HubSlot};
    let slot: s3lite_state::Svc<dyn HubAny> = s3lite_state::Svc::new();
    assert!(slot.concrete_now::<Thing>().is_none());
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| slot.concrete::<Thing>())).is_err(), "an empty slot has nothing to give");
    slot.install_concrete(std::sync::Arc::new(Thing));
    let _ = slot.concrete::<Thing>();
    assert!(slot.concrete_now::<Thing>().is_some());
}

#[test]
fn the_region_of_the_ports_is_the_region_of_the_site_and_a_directory_tells_its_path() {
    let bed = HostBed::new();
    bed.site.set(s3lite_config::internal::config::Site { name: "site-a".to_string(), region: "eu-west-1".to_string() });
    assert_eq!(bed.ports().region(), "eu-west-1");
    assert_eq!(crate::ConfigDir { path: "/etc/s3lite".to_string() }.get_value(), "/etc/s3lite");
}

#[test]
fn the_kms_slot_answers_none_until_a_kms_is_installed() {
    use crate::KmsAccess;
    assert!(HostBed::new().kms.kms().is_none());
}

#[test]
fn a_hub_is_reached_as_any_and_as_an_arc_of_any() {
    use crate::HubAny;
    let thing = std::sync::Arc::new(Thing);
    assert!(thing.hub_as_any().is::<Thing>());
    assert!(thing.hub_into_any_arc().downcast::<Thing>().is_ok());
}
