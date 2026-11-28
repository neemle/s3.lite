use super::EXITS;
use anyhow::{Error, anyhow};
use crate::internal::logger;
use crate::cmd::{AppState, FormatInitError, FormatPool, connect_load_init_formats, log_format_wait, offline_drives_error, print_endpoint_error, wait_for_format_erasure};
use std::sync::Arc;
use std::time::{Duration, Instant};
use s3lite_types::cmd::{Endpoint, Endpoints, StorageError};
use s3lite_types::domain::types::{ErasureError, PeerError, RequestError};
use s3lite_erasure::cmd::FormatErasureV3;
use std::collections::HashMap;
use std::path::PathBuf;
use crate::prepare_storage::prepare_storage_tests::dirs::Dirs;
use crate::prepare_storage::prepare_storage_tests::node::Node;

/// From now on a fatal log of this thread is recorded instead of ending the process.
fn catch_exits() {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| *logger::EXIT_FUNC.write() = Arc::new(|code| EXITS.with(|exits| exits.borrow_mut().push(code))));
    EXITS.with(|exits| exits.borrow_mut().clear());
}

fn exits() -> Vec<i32> {
    EXITS.with(|exits| exits.borrow().clone())
}

pub(super) fn read_all(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    paths.iter().map(|path| std::fs::read(path).expect("a file")).collect()
}

// ----------------------------------------------------------------------------- what is reported about an endpoint

fn counts(app: &AppState, endpoint: &Endpoint) -> HashMap<String, i64> {
    app.cells.rt.print_endpoint_error_state.lock().get(&endpoint.string()).cloned().unwrap_or_default()
}

#[tokio::test]
async fn an_error_of_an_endpoint_is_printed_once_when_asked_once_and_again_after_two_more_occurrences_otherwise() {
    let dirs = Dirs::new("print", 2);
    let node = Node::over(&dirs);
    let (app, endpoint) = (node.deps.app, node.pools[0].endpoints[0].clone());
    let other = node.pools[0].endpoints[1].clone();
    let error = anyhow!("the drive does not answer");
    let call = |endpoint: &Endpoint, once: bool| print_endpoint_error(app.host_ports(), endpoint, &error, once);
    let count = || counts(app, &endpoint).get("the drive does not answer").copied();

    call(&endpoint, true);
    assert_eq!(count(), Some(1), "the first report counts the error");
    call(&endpoint, true);
    assert_eq!(count(), Some(1), "a report that is only made once is not repeated");

    // the reports that are not limited to one count up; the third occurrence is printed and the count goes back by two
    let mut seen = Vec::new();
    for _ in 0..6 {
        call(&endpoint, false);
        seen.push(count());
    }
    assert_eq!(seen, vec![Some(2), Some(3), Some(2), Some(3), Some(2), Some(3)]);

    // an endpoint that was not reported before starts to count at one, and another error of an endpoint is counted apart
    call(&other, false);
    assert_eq!(counts(app, &other).get("the drive does not answer"), Some(&1));
    print_endpoint_error(app.host_ports(), &endpoint, &anyhow!("another error"), false);
    assert_eq!(counts(app, &endpoint).get("another error"), Some(&1));
    assert_eq!(counts(app, &endpoint).get("the drive does not answer"), Some(&3));
}

#[test]
fn a_wait_for_the_formats_goes_on_for_every_error_that_a_later_try_can_cure_and_ends_for_any_other() {
    let started = Instant::now();
    let curable: Vec<Error> = vec![
        PeerError::NotFirstDisk.into(),
        PeerError::FirstDiskWait.into(),
        ErasureError::ReadQuorum.into(),
        ErasureError::WriteQuorum.into(),
        FormatInitError::ErasureV3ThisEmpty.into(),
        Error::from(ErasureError::ReadQuorum).context("wrapped (offline-drives=2/4)"),
    ];
    for error in curable {
        let text = format!("{error:#}");
        assert!(log_format_wait(error, 4, started).is_ok(), "{text}");
    }

    let refused = log_format_wait(anyhow!("the drives belong to another deployment"), 4, started).expect_err("an error that waiting does not cure");
    assert_eq!(refused.to_string(), "the drives belong to another deployment");
    assert!(log_format_wait(StorageError::DiskNotFound.into(), 4, started).is_err());
}

#[test]
fn the_quorum_error_names_the_drives_that_did_not_answer_and_stays_the_quorum_error() {
    let formats = vec![Some(FormatErasureV3::default()), None, None, Some(FormatErasureV3::default())];

    let error = offline_drives_error(ErasureError::ReadQuorum.into(), &formats);

    assert!(error.to_string().contains("(offline-drives=2/4)"), "{error:#}");
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "a node that starts before its peers keeps waiting only if the quorum error is in the chain");
}

// ----------------------------------------------------------------------------- the drives that cannot be used

#[tokio::test]
async fn the_drives_of_a_deployment_with_several_endpoints_that_cannot_be_used_are_reported_and_retried() {
    catch_exits();
    let dirs = Dirs::new("log-retry", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);
    let errors: Vec<Option<Error>> = vec![None, Some(StorageError::DiskNotFound.into()), Some(StorageError::XLBackend.into()), Some(anyhow!("a broken drive"))];

    pool.log_drive_errors(&node.deps, false, &errors).await;
    // a drive that does not answer is looked for on the network when the report is verbose
    pool.log_drive_errors(&node.deps, true, &errors).await;
    pool.log_drive_error(&node.deps, true, 2, &StorageError::UnformattedDisk.into()).await;

    assert!(exits().is_empty(), "with other endpoints to wait for no drive is fatal: {:?}", exits());
}

#[tokio::test]
async fn a_deployment_of_one_endpoint_ends_when_its_drive_cannot_be_used() {
    catch_exits();
    let dirs = Dirs::new("log-fatal", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    pool.log_drive_error(&node.deps, false, 0, &anyhow!("a broken drive")).await;
    assert_eq!(exits(), vec![1], "an unusable drive of a single endpoint is fatal");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::DiskNotFound.into()).await;
    assert_eq!(exits(), vec![1, 1], "so is a drive that cannot be reached");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::UnformattedDisk.into()).await;
    assert_eq!(exits(), vec![1, 1], "a drive that is only unformatted is not an error");
}

#[tokio::test]
async fn the_formats_of_drives_that_are_all_unreachable_are_reported_as_a_lack_of_quorum_with_their_count() {
    catch_exits();
    let dirs = Dirs::new("load-unreachable", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    let error = connect_load_init_formats(&node.deps, true, &[None], &pool).await.expect_err("no format in quorum");

    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:#}");
    assert!(error.to_string().contains("(offline-drives=1/1)"), "{error:#}");
    assert_eq!(exits(), vec![1], "the only drive of the deployment cannot be reached");
}

// ----------------------------------------------------------------------------- the wait for the formats

#[tokio::test]
async fn a_pool_without_endpoints_or_with_an_empty_shape_is_an_invalid_argument() {
    let dirs = Dirs::new("shape", 4);
    let node = Node::over(&dirs);
    let endpoints = node.pools[0].endpoints.clone();
    let empty = Endpoints::default();
    let shapes = [
        FormatPool { first_disk: true, endpoints: &empty, pool_count: 1, set_count: 1, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 0, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 1, set_drive_count: 0, deployment_id: "" },
    ];

    for pool in shapes {
        let error = wait_for_format_erasure(&node.deps, &pool).await.err().expect("refused");
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_formats_the_drives_and_a_later_start_reads_the_same_format_back() {
    let dirs = Dirs::new("format-first", 4);
    let node = Node::over(&dirs);

    let (disks, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");

    assert!(disks.iter().all(Option::is_some) && disks.len() == 4);
    assert_eq!((format.erasure.sets.len(), format.erasure.sets[0].len()), (1, 4));
    assert!(!format.format_meta_v1.id.is_empty());
    assert_eq!(node.deps.host.node.deployment_id(), format.format_meta_v1.id, "the deployment ID is taken from the format");
    for drive in 0..4 {
        assert!(dirs.format_file(drive, &node.deps).exists(), "the format of drive {drive}");
    }

    let (_, again) = wait_for_format_erasure(&node.deps, &node.pool(false)).await.expect("the formats are read back");
    assert_eq!(again.format_meta_v1.id, format.format_meta_v1.id);
    assert_eq!(again.erasure.sets, format.erasure.sets);
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_whose_formats_name_no_deployment_end_the_start() {
    let dirs = Dirs::new("format-no-id", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    for drive in 0..4 {
        let file = dirs.format_file(drive, &node.deps);
        let text = std::fs::read_to_string(&file).expect("the format");
        assert!(text.contains(&format.format_meta_v1.id));
        std::fs::write(&file, text.replace(&format.format_meta_v1.id, "")).expect("the format has no deployment ID");
    }

    let error = wait_for_format_erasure(&node.deps, &node.pool(false)).await.err().expect("the start is refused");

    assert!(error.to_string().contains("deployment ID missing"), "{error:#}");
}

#[tokio::test]
async fn drives_that_are_all_the_same_unusable_thing_end_the_start_with_that_error() {
    let dirs = Dirs::new("format-files", 4);
    for drive in 0..4 {
        dirs.make_a_file(drive);
    }
    let node = Node::over(&dirs);

    let error = wait_for_format_erasure(&node.deps, &node.pool(true)).await.err().expect("the start is refused");

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotDir), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_first_waits_for_the_first_one_to_format_the_drives_until_it_is_stopped() {
    let dirs = Dirs::new("format-not-first", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);

    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), node.stop_after(1500));

    let error = result.err().expect("the wait ends with the stop");
    assert!(error.to_string().contains("gracefully stopped"), "{error:#}");
    assert!(!dirs.format_file(0, &node.deps).exists(), "a server that is not the first formats nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_waits_for_the_other_drives_to_come_back_with_their_formats() {
    let dirs = Dirs::new("format-first-waits", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    let files: Vec<PathBuf> = (1..4).map(|drive| dirs.format_file(drive, &node.deps)).collect();
    let saved = read_all(&files);
    for file in &files {
        std::fs::remove_file(file).expect("a format is lost");
    }
    let pool = node.pool(true);
    let restore = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        for (file, content) in files.iter().zip(&saved) {
            std::fs::write(file, content).expect("the format is back");
        }
    };

    let started = Instant::now();
    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), restore);

    let (_, waited) = result.expect("the start goes on when the formats are back");
    assert_eq!(waited.format_meta_v1.id, format.format_meta_v1.id);
    assert!(started.elapsed() >= Duration::from_millis(1400), "it waited for the drives");
}

fn in_memory_endpoints(count: usize) -> Endpoints {
    Endpoints(
        (0..count)
            .map(|index| s3lite_types::cmd::new_endpoint(&format!("http://node-{index}.invalid:9000/archive")).unwrap())
            .collect(),
    )
}

#[test]
fn a_drive_position_requires_a_matching_format_and_an_online_identifier() {
    use crate::{find_disk_index, find_disk_index_by_disk_id};
    use s3lite_erasure::cmd::OFFLINE_DISK_UUID;

    let mut reference = FormatErasureV3::default();
    reference.erasure.sets = [["first", "second"], ["third", OFFLINE_DISK_UUID]]
        .map(|set| set.map(str::to_string).to_vec())
        .to_vec();
    let mut candidate = reference.clone();
    candidate.erasure.this = "third".to_string();
    assert_eq!(find_disk_index(&reference, &candidate).unwrap(), (1, 0));
    assert_eq!(find_disk_index_by_disk_id(&reference, "second").unwrap(), (0, 1));
    let error = find_disk_index_by_disk_id(&reference, "").unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));
    assert!(
        find_disk_index_by_disk_id(&reference, "unknown")
            .unwrap_err()
            .to_string()
            .contains("DriveID: unknown not found")
    );
    assert!(
        find_disk_index_by_disk_id(&reference, OFFLINE_DISK_UUID)
            .unwrap_err()
            .to_string()
            .contains("is offline")
    );

    candidate.erasure.this = OFFLINE_DISK_UUID.to_string();
    assert!(
        find_disk_index(&reference, &candidate)
            .unwrap_err()
            .to_string()
            .contains("is offline")
    );
    candidate.erasure.this = "third".to_string();
    candidate.erasure.sets[0].swap(0, 1);
    assert!(
        find_disk_index(&reference, &candidate)
            .unwrap_err()
            .to_string()
            .contains("positions 0:0 do not match")
    );
}

#[test]
fn heal_drive_statuses_preserve_endpoint_order_and_distinguish_missing_and_offline_formats() {
    use crate::{admin_types, formats_to_drives_info};

    let endpoints = in_memory_endpoints(5);
    let mut format = FormatErasureV3::default();
    format.erasure.this = "online-format".to_string();
    let formats = [Some(format), None, None, None, None];
    let errors = [
        None,
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::DiskNotFound.into()),
        Some(anyhow!("bad drive format")),
        None,
    ];
    let drives = formats_to_drives_info(&endpoints, &formats, &errors);
    assert_eq!(
        drives.iter().map(|disk| disk.state.as_str()).collect::<Vec<_>>(),
        [
            admin_types::DRIVE_STATE_OK,
            admin_types::DRIVE_STATE_MISSING,
            admin_types::DRIVE_STATE_OFFLINE,
            admin_types::DRIVE_STATE_CORRUPT,
            admin_types::DRIVE_STATE_CORRUPT,
        ]
    );
    for (index, disk) in drives.iter().enumerate() {
        assert_eq!(disk.endpoint, endpoints[index].string());
        assert_eq!(disk.uuid, if index == 0 { "online-format" } else { "" });
    }
}

#[test]
fn each_supported_hash_algorithm_uses_its_documented_hash_and_rejects_a_missing_set() {
    use crate::{crc_hash_mod, hash_key, sip_hash_mod};
    use s3lite_erasure::cmd::{
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1 as CRC,
        FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2 as SIP_V2,
        FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3 as SIP_V3,
    };

    let deployment = std::array::from_fn(|index| index as u8);
    // Published CRC-32 and SipHash-2-4 check vectors reduced to seven slots.
    assert_eq!(crc_hash_mod("123456789", 7), (0xcbf4_3926u64 % 7) as i32);
    assert_eq!(sip_hash_mod("", 7, deployment), (0x726f_db47_dd0e_0e31u64 % 7) as i32);
    assert_eq!(hash_key(CRC, "123456789", 7, deployment), 5);
    assert_eq!(hash_key(SIP_V2, "", 7, deployment), 5);
    assert_eq!(hash_key(SIP_V3, "", 7, deployment), 5);
    assert_eq!(hash_key("unknown", "reports", 7, deployment), -1);
    assert_eq!(hash_key(CRC, "reports", 0, deployment), -1);
    assert_eq!(hash_key(SIP_V3, "reports", -1, deployment), -1);
}

#[tokio::test]
async fn invalid_format_shapes_are_refused_before_initializing_any_endpoint() {
    let deps = crate::ObjectLayerDeps::standalone();
    let empty = Endpoints::default();
    let endpoints = in_memory_endpoints(2);
    for (endpoints, set_count, set_drive_count) in [(&empty, 1, 2), (&endpoints, 0, 2), (&endpoints, 1, 0)] {
        let pool = FormatPool {
            first_disk: true,
            endpoints,
            pool_count: 1,
            set_count,
            set_drive_count,
            deployment_id: "",
        };
        let result = wait_for_format_erasure(&deps, &pool).await;
        assert!(s3lite_errkit::has(
            &result.err().expect("invalid shape"),
            &RequestError::InvalidArgument
        ));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum BucketCall {
    Inspect(String),
    Heal {
        bucket: String,
        recreate: bool,
        remove: bool,
    },
    Create(String),
    Delete(String),
}

struct MemoryBucketPeer {
    id: &'static str,
    pools: parking_lot::Mutex<Vec<i64>>,
    buckets: Vec<crate::BucketInfo>,
    list_error: Option<StorageError>,
    delete_error: Option<StorageError>,
    heal_error: Option<StorageError>,
    make_error: Option<StorageError>,
    calls: parking_lot::Mutex<Vec<BucketCall>>,
}

impl MemoryBucketPeer {
    fn new(id: &'static str, pool: i64, buckets: &[&str]) -> Self {
        Self {
            id,
            pools: parking_lot::Mutex::new(vec![pool]),
            buckets: buckets
                .iter()
                .map(|name| crate::BucketInfo {
                    name: (*name).to_string(),
                    ..Default::default()
                })
                .collect(),
            list_error: None,
            delete_error: None,
            heal_error: None,
            make_error: None,
            calls: parking_lot::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl crate::PeerS3Client for MemoryBucketPeer {
    async fn list_buckets(
        &self,
        _: &s3lite_ctx::Ctx,
        _: crate::BucketOptions,
    ) -> anyhow::Result<Vec<crate::BucketInfo>> {
        match self.list_error {
            Some(error) => Err(error.into()),
            None => Ok(self.buckets.clone()),
        }
    }

    async fn get_bucket_info(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        _: crate::BucketOptions,
    ) -> anyhow::Result<crate::BucketInfo> {
        self.calls.lock().push(BucketCall::Inspect(bucket.to_string()));
        self.buckets
            .iter()
            .find(|info| info.name == bucket)
            .cloned()
            .ok_or_else(|| StorageError::VolumeNotFound.into())
    }

    async fn heal_bucket(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        options: crate::admin_types::HealOpts,
    ) -> anyhow::Result<crate::admin_types::HealResultItem> {
        self.calls.lock().push(BucketCall::Heal {
            bucket: bucket.to_string(),
            recreate: options.recreate,
            remove: options.remove,
        });
        if let Some(error) = self.heal_error {
            return Err(error.into());
        }
        let mut result = crate::admin_types::HealResultItem::default();
        result.before.drives.push(crate::admin_types::HealDriveInfo {
            endpoint: self.id.to_string(),
            state: "before".to_string(),
            ..Default::default()
        });
        result.after.drives.push(crate::admin_types::HealDriveInfo {
            endpoint: self.id.to_string(),
            state: "after".to_string(),
            ..Default::default()
        });
        Ok(result)
    }

    async fn make_bucket(&self, _: &s3lite_ctx::Ctx, bucket: &str, _: crate::MakeBucketOptions) -> anyhow::Result<()> {
        self.calls.lock().push(BucketCall::Create(bucket.to_string()));
        self.make_error.map_or(Ok(()), |error| Err(error.into()))
    }

    async fn delete_bucket(
        &self,
        _: &s3lite_ctx::Ctx,
        bucket: &str,
        _: crate::DeleteBucketOptions,
    ) -> anyhow::Result<()> {
        self.calls.lock().push(BucketCall::Delete(bucket.to_string()));
        self.delete_error.map_or(Ok(()), |error| Err(error.into()))
    }

    fn set_pools(&self, pools: Vec<i64>) {
        *self.pools.lock() = pools;
    }

    fn get_pools(&self) -> Vec<i64> {
        self.pools.lock().clone()
    }
}

fn cluster_with(peers: &[Arc<MemoryBucketPeer>], pools_count: usize) -> crate::S3PeerSys {
    let app = Box::leak(Box::new(AppState::new()));
    crate::S3PeerSys {
        peer_clients: peers
            .iter()
            .map(|peer| peer.clone() as Arc<dyn crate::PeerS3Client>)
            .collect(),
        pools_count,
        heal: &app.heal,
    }
}

#[tokio::test]
async fn cluster_listing_excludes_buckets_seen_on_a_single_peer_and_delete_is_idempotent() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("one", 0, &["published", "stale"]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("two", 0, &["published"]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("three", 0, &[]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("four", 0, &[]) }),
    ];
    let cluster = cluster_with(&peers, 1);
    let list = cluster.list_buckets(&ctx, Default::default()).await.unwrap();
    assert_eq!(list.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), ["published"]);
    cluster.delete_bucket(&ctx, "retired", Default::default()).await.unwrap();
    assert!(peers.iter().all(|peer| *peer.calls.lock() == [BucketCall::Delete("retired".into())]));
}

#[tokio::test]
async fn cluster_creation_and_lookup_both_surface_their_failed_pool_quorum() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = ["one", "two", "three"].map(|id| Arc::new(MemoryBucketPeer {
        make_error: Some(StorageError::VolumeExists), ..MemoryBucketPeer::new(id, 0, &[])
    }));
    let cluster = cluster_with(&peers, 1);
    let missing = cluster.get_bucket_info(&ctx, "retired", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::VolumeNotFound));
    let already_created = cluster.make_bucket(&ctx, "published", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketExists>(&already_created).is_some(), "{already_created:?}");
}

#[tokio::test]
async fn cluster_heal_reports_responding_peers_and_distinguishes_read_from_write_quorum() {
    let ctx = s3lite_ctx::Ctx::background();
    let healthy = |name| Arc::new(MemoryBucketPeer::new(name, 0, &["published"]));
    let failing = |name, error| Arc::new(MemoryBucketPeer {
        heal_error: Some(error), ..MemoryBucketPeer::new(name, 0, &["published"])
    });
    let peers = [healthy("one"), healthy("two"), healthy("three"), failing("four", StorageError::DiskAccessDenied), failing("five", StorageError::DiskNotFound)];
    let options = crate::admin_types::HealOpts { recreate: true, ..Default::default() };
    let cluster = cluster_with(&peers, 1);
    let confirmed = cluster.heal_bucket(&ctx, "published", options.clone()).await.unwrap();
    assert_eq!(confirmed.after.drives.iter().map(|drive| drive.endpoint.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);

    let partial = [peers[0].clone(), peers[1].clone(), peers[3].clone(), peers[4].clone(), failing("six", StorageError::FaultyDisk)];
    let write_failure = cluster_with(&partial, 1).heal_bucket(&ctx, "published", options.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::InsufficientWriteQuorum>(&write_failure).is_some(), "{write_failure:?}");

    let unavailable = [failing("one", StorageError::VolumeNotEmpty), failing("two", StorageError::VolumeNotEmpty), failing("three", StorageError::VolumeNotEmpty)];
    let read_failure = cluster_with(&unavailable, 1).heal_bucket(&ctx, "published", options).await.unwrap_err();
    assert!(s3lite_errkit::has(&read_failure, &StorageError::VolumeNotEmpty), "{read_failure:?}");
}

#[tokio::test]
async fn bucket_reads_merge_each_pools_quorum_and_keep_peer_failures_typed() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer::new("first", 0, &["shared", "reports"])),
        Arc::new(MemoryBucketPeer::new("second", 0, &["reports", "shared"])),
        Arc::new(MemoryBucketPeer::new("third", 1, &["shared", "archive"])),
        Arc::new(MemoryBucketPeer::new("fourth", 1, &["archive", "shared"])),
    ];
    let cluster = cluster_with(&peers, 2);
    let buckets = cluster.list_buckets(&ctx, Default::default()).await.unwrap();
    assert_eq!(
        buckets.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(),
        ["archive", "reports", "shared"]
    );
    assert_eq!(
        cluster
            .get_bucket_info(&ctx, "shared", Default::default())
            .await
            .unwrap()
            .name,
        "shared"
    );

    let mut failed = MemoryBucketPeer::new("failed", 1, &[]);
    failed.list_error = Some(StorageError::VolumeNotFound);
    let failed = Arc::new(failed);
    let separate_pool_failed = cluster_with(&[peers[0].clone(), peers[1].clone(), failed.clone(), failed], 2);
    let error = separate_pool_failed
        .list_buckets(&ctx, Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));
    let empty = cluster_with(&[], 0);
    let error = empty
        .get_bucket_info(&ctx, "archive", Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotFound>(&error).is_some());
}

#[tokio::test]
async fn a_failed_bucket_delete_rolls_back_unless_recreation_is_disabled() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer {
            delete_error: Some(StorageError::VolumeNotEmpty),
            ..MemoryBucketPeer::new("first", 0, &[])
        }),
        Arc::new(MemoryBucketPeer {
            delete_error: Some(StorageError::VolumeNotEmpty),
            ..MemoryBucketPeer::new("second", 0, &[])
        }),
        Arc::new(MemoryBucketPeer::new("third", 0, &[])),
    ];
    let cluster = cluster_with(&peers, 1);
    let error = cluster
        .delete_bucket(&ctx, "archive", Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotEmpty>(&error).is_some());
    let options = crate::DeleteBucketOptions {
        no_recreate: true,
        ..Default::default()
    };
    let error = cluster.delete_bucket(&ctx, "archive", options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotEmpty>(&error).is_some());
    for peer in &peers {
        assert_eq!(
            peer.calls.lock().as_slice(),
            [
                BucketCall::Delete("archive".to_string()),
                BucketCall::Create("archive".to_string()),
                BucketCall::Delete("archive".to_string()),
            ]
        );
    }
}

#[tokio::test]
async fn bucket_healing_probes_absence_and_preserves_each_peers_drive_report() {
    let ctx = s3lite_ctx::Ctx::background();
    let first = Arc::new(MemoryBucketPeer::new("first", 0, &[]));
    let second = Arc::new(MemoryBucketPeer::new("second", 0, &[]));
    let cluster = cluster_with(&[first.clone(), second.clone()], 1);
    let healed = cluster.heal_bucket(&ctx, "archive", Default::default()).await.unwrap();
    assert_eq!(healed.bucket, "archive");
    assert_eq!(healed.set_count, -1);
    assert_eq!(
        healed
            .before
            .drives
            .iter()
            .map(|drive| drive.endpoint.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(
        healed
            .after
            .drives
            .iter()
            .map(|drive| drive.state.as_str())
            .collect::<Vec<_>>(),
        ["after", "after"]
    );

    let forced = crate::admin_types::HealOpts {
        recreate: true,
        ..Default::default()
    };
    cluster.heal_bucket(&ctx, "archive", forced).await.unwrap();
    for peer in [first, second] {
        assert_eq!(
            peer.calls.lock().as_slice(),
            [
                BucketCall::Inspect("archive".to_string()),
                BucketCall::Heal {
                    bucket: "archive".to_string(),
                    recreate: false,
                    remove: true
                },
                BucketCall::Heal {
                    bucket: "archive".to_string(),
                    recreate: true,
                    remove: false
                },
            ]
        );
    }
}
