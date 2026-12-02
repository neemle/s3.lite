//! Whether one CORS event is allowed to change the stored configuration of a bucket.
use super::*;
use s3lite_time::Timestamp;

const CONFIG: &[u8] = b"<CORSConfiguration/>";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn stored(created: i64, cors_updated_at: i64) -> BucketMetadata {
    BucketMetadata { created: at(created), cors_config_xml: CONFIG.to_vec(), cors_config_updated_at: at(cors_updated_at), ..Default::default() }
}

fn event(source_updated_at: Timestamp, config: Option<Vec<u8>>, local: bool) -> CorsUpdate<'static> {
    CorsUpdate { bucket: "photos", config_data: config, source_updated_at, local }
}

#[test]
fn a_local_change_is_always_stamped_after_the_configuration_it_replaces() {
    let metadata = stored(1_700_000_000, 1_700_000_500);
    let updated_at = event(Timestamp::default(), Some(CONFIG.to_vec()), true).effective_updated_at(&metadata).expect("a local change is never dropped");
    assert!(updated_at > metadata.cors_config_updated_at, "the local update is stamped after the stored configuration, whatever the event carried");
    assert!(updated_at >= metadata.created, "and after the lineage floor of the bucket");
}

#[test]
fn an_event_from_an_older_incarnation_of_the_bucket_changes_nothing() {
    let metadata = stored(1_700_000_000, 0);
    assert!(event(at(1_699_999_000), Some(CONFIG.to_vec()), false).effective_updated_at(&metadata).is_none(), "the bucket was created after the event was made");
}

#[test]
fn a_remote_event_replaces_the_stored_configuration_only_while_it_is_newer() {
    let metadata = stored(1_700_000_000, 1_700_000_500);

    let newer = event(at(1_700_001_000), Some(CONFIG.to_vec()), false).effective_updated_at(&metadata);
    assert_eq!(newer, Some(at(1_700_001_000)), "the remote configuration is newer than the stored one, so it wins with its own stamp");

    let older = event(at(1_700_000_400), Some(CONFIG.to_vec()), false).effective_updated_at(&metadata);
    assert_eq!(older, None, "the stored configuration is newer, so the event is dropped");

    let same = event(at(1_700_000_500), Some(CONFIG.to_vec()), false).effective_updated_at(&metadata);
    assert_eq!(same, None, "an event that matches the stored state changes nothing");

    let removed = event(at(1_700_001_000), None, false).effective_updated_at(&metadata);
    assert_eq!(removed, Some(at(1_700_001_000)), "a newer event with no configuration is a deletion of the stored one");
}