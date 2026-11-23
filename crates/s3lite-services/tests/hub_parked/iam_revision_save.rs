//! The revision-checked write of IAM records (`save_iam_revision`): creates, edits, expiries and revocations ordered against
//! the record stored now, replicated events that arrive late, tombstones, and the checks of the parent of a mapping.
use anyhow::anyhow;
use s3lite_types::domain::types::typed_errors::{IamError, RequestError};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_ports::cmd::iam_cache::IamRecordBoundary;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::reloc::iam::{
    IamRevision, MappedPolicy, REG_USER, STS_USER, SVC_USER, UserIdentity, get_group_info_path,
    get_mapped_policy_path, get_user_identity_path, new_group_info,
};
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_erasure::env::EngineHost;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam::{
    IamExpireIdentity, IamGroupRevocation, IamIdentityCreate, IamIdentityEdit, IamRevisionError,
    IamRevisionTarget, IamStoreSlots, IamUserRevocation, load_iam_revision, save_iam_revision,
    with_iam_replication_time,
};
use s3lite_metacache::host::MetacacheHost;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, ObjectIO};
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use super::fixture::TestServer;
use s3lite_notify::internal::event::target;
use s3lite_services::internal::auth;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::any::Any;
use std::time::Duration;

/// A fixed moment `seconds` after a base that lies in the past.
fn at(seconds: i64) -> Timestamp {
    Timestamp(chrono::DateTime::from_timestamp(1_700_000_000 + seconds, 0).expect("a timestamp"))
}

/// The context of an event that a peer site replicated, which happened at `seconds`.
fn replicated(seconds: i64) -> Ctx {
    with_iam_replication_time(&Ctx::background(), at(seconds))
}

fn is(error: &anyhow::Error, expected: IamRevisionError) -> bool {
    s3lite_errkit::has(error, &expected)
}

fn identity(access_key: &str, updated_at: Timestamp) -> UserIdentity {
    let credentials = auth::Credentials { access_key: access_key.into(), secret_key: "secret-key-0123".into(), ..Default::default() };
    UserIdentity { version: 1, credentials, updated_at, ..Default::default() }
}

async fn save(server: &TestServer, ctx: &Ctx, path: &str, item: &mut (dyn Any + Send + Sync)) -> anyhow::Result<()> {
    let store = server.app.iam.store();
    let target = IamRevisionTarget { path, opts: Vec::new() };
    save_iam_revision(&AuthCtx::of(server.app), ctx, store.iam_storage_api.as_ref(), target, item).await
}

async fn revision(server: &TestServer, path: &str) -> IamRevision {
    let store = server.app.iam.store();
    load_iam_revision(&Ctx::background(), store.iam_storage_api.as_ref(), path).await.expect("the revision")
}

/// Stores raw bytes as a record below the configuration prefix of the system bucket.
async fn store_raw(server: &TestServer, path: &str, bytes: &[u8]) {
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, path, bytes).await;
}

async fn create(server: &TestServer, ctx: &Ctx, path: &str, access_key: &str) -> anyhow::Result<()> {
    let mut operation = IamIdentityCreate { user_identity: identity(access_key, Timestamp::default()) };
    save(server, ctx, path, &mut operation).await
}

async fn revoke_user(server: &TestServer, ctx: &Ctx, path: &str) -> anyhow::Result<()> {
    save(server, ctx, path, &mut IamUserRevocation::default()).await
}

async fn revoke_group(server: &TestServer, ctx: &Ctx, path: &str, require_empty: bool) -> anyhow::Result<()> {
    save(server, ctx, path, &mut IamGroupRevocation { require_empty, ..Default::default() }).await
}

fn edit_with(access_key: &str, edit: impl Fn(&mut UserIdentity) -> anyhow::Result<()> + Send + Sync + 'static) -> IamIdentityEdit {
    IamIdentityEdit { user_identity: UserIdentity::default(), access_key: access_key.to_string(), edit: Box::new(edit), unchanged: false }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_create_never_replaces_a_live_record_but_recreates_a_deleted_one() {
    let server = TestServer::start("rev-create").await;
    let ctx = Ctx::background();
    let path = get_user_identity_path("svc-1", SVC_USER);

    create(&server, &ctx, &path, "svc-1").await.expect("a new record");
    let again = create(&server, &ctx, &path, "svc-1").await.unwrap_err();
    assert!(again.to_string().contains("access key already exists in storage"), "{again:#}");

    revoke_user(&server, &ctx, &path).await.expect("the revocation");
    let deleted = revision(&server, &path).await;
    assert!(deleted.deleted);
    revoke_user(&server, &ctx, &path).await.expect("a tombstone stays as it is");
    assert!(revision(&server, &path).await.timestamp().is_equal(&deleted.timestamp()), "a local revocation does not advance a tombstone");
    create(&server, &ctx, &path, "svc-1").await.expect("a deleted access key can be recreated");
    assert!(!revision(&server, &path).await.deleted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_create_over_a_record_that_cannot_be_read_is_refused() {
    let server = TestServer::start("rev-create-damaged").await;
    let path = get_user_identity_path("svc-2", SVC_USER);
    // the revision of the record reads, the identity does not
    store_raw(&server, &path, br#"{"version":"not a number"}"#).await;

    let refused = create(&server, &Ctx::background(), &path, "svc-2").await.unwrap_err();

    assert!(!s3lite_errkit::has(&refused, &ConfigError::NotFound), "{refused:#}");
    assert!(!refused.to_string().contains("already exists"), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_applies_to_the_stored_record_and_a_change_to_nothing_writes_nothing() {
    let server = TestServer::start("rev-edit").await;
    let ctx = Ctx::background();
    let path = get_user_identity_path("bob", REG_USER);
    // a record without the access key: the path names it
    save(&server, &ctx, &path, &mut identity("", at(10))).await.expect("the record");

    let mut renamed = edit_with("bob", |stored| {
        stored.credentials.secret_key = "another-secret-key".into();
        Ok(())
    });
    save(&server, &ctx, &path, &mut renamed).await.expect("the edit");
    assert_eq!(renamed.user_identity.credentials.access_key, "bob");
    assert!(!renamed.unchanged);

    let mut unchanged = edit_with("bob", |_| Err(anyhow::Error::new(IamRevisionError::IdentityUnchanged)));
    let before = revision(&server, &path).await;
    save(&server, &ctx, &path, &mut unchanged).await.expect("nothing to write is no failure");
    assert!(unchanged.unchanged);
    assert_eq!(unchanged.user_identity.credentials.secret_key.to_string(), "another-secret-key");
    assert!(revision(&server, &path).await.timestamp().is_equal(&before.timestamp()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_of_a_deleted_identity_is_refused_or_acknowledged_by_the_age_of_the_event() {
    let server = TestServer::start("rev-edit-deleted").await;
    let path = get_user_identity_path("carol", REG_USER);
    save(&server, &Ctx::background(), &path, &mut identity("carol", at(10))).await.expect("the record");
    revoke_user(&server, &Ctx::background(), &path).await.expect("the revocation");
    let noop = || edit_with("carol", |_| Ok(()));

    let local = save(&server, &Ctx::background(), &path, &mut noop()).await.unwrap_err();
    assert!(is(&local, IamRevisionError::IdentityGone), "{local:#}");
    let late = save(&server, &replicated(5), &path, &mut noop()).await.unwrap_err();
    assert!(is(&late, IamRevisionError::StaleUpdate), "an edit from before the deletion is acknowledged: {late:#}");
    let later = Timestamp(chrono::Utc::now() + chrono::Duration::hours(1));
    let newer = save(&server, &with_iam_replication_time(&Ctx::background(), later), &path, &mut noop()).await.unwrap_err();
    assert!(is(&newer, IamRevisionError::IdentityGone), "{newer:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_expiry_of_a_record_that_is_absent_or_still_valid_writes_nothing() {
    let server = TestServer::start("rev-expire").await;
    let ctx = Ctx::background();
    let path = get_user_identity_path("session-a", SVC_USER);

    save(&server, &ctx, &path, &mut IamExpireIdentity {}).await.expect("nothing stored");
    assert!(revision(&server, &path).await.timestamp().is_zero());

    let mut valid = identity("session-a", at(10));
    valid.credentials.expiration = Timestamp(chrono::Utc::now() + chrono::Duration::hours(1));
    save(&server, &replicated(10), &path, &mut valid).await.expect("the record");
    save(&server, &ctx, &path, &mut IamExpireIdentity {}).await.expect("not expired");
    assert!(!revision(&server, &path).await.deleted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_of_a_kind_the_store_does_not_know_is_refused() {
    let server = TestServer::start("rev-unknown").await;
    let refused = save(&server, &Ctx::background(), "config/iam/users/x/identity.json", &mut 5u32).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &RequestError::InvalidArgument), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revocation_boundary_in_the_context_raises_the_boundary_of_the_record() {
    let server = TestServer::start("rev-boundary").await;
    let path = get_user_identity_path("dave", REG_USER);
    let ctx = Ctx::background().with_value(IamRecordBoundary(at(900)));

    save(&server, &ctx, &path, &mut identity("dave", at(10))).await.expect("the record");

    assert!(revision(&server, &path).await.revoked_before.is_equal(&at(900)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_with_active_members_is_not_revoked_when_it_has_to_be_empty() {
    let server = TestServer::start("rev-group-members").await;
    let ctx = Ctx::background();
    let path = get_group_info_path("devs");
    let mut group = new_group_info(vec!["erin".to_string()]);
    group.member_grants.insert("erin".to_string(), at(20));
    save(&server, &ctx, &path, &mut group).await.expect("the group");

    let refused = revoke_group(&server, &ctx, &path, true).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::GroupNotEmpty), "{refused:#}");

    revoke_group(&server, &ctx, &path, false).await.expect("a group that need not be empty");
    assert!(revision(&server, &path).await.deleted);
    revoke_group(&server, &ctx, &path, false).await.expect("a tombstone stays as it is");
    revoke_group(&server, &ctx, &path, true).await.expect("a deleted group is empty");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_revocation_of_a_group_keeps_the_newer_record_and_only_raises_its_boundary() {
    let server = TestServer::start("rev-group-retained").await;
    let path = get_group_info_path("ops");
    let mut group = new_group_info(vec!["frank".to_string()]);
    save(&server, &replicated(500), &path, &mut group).await.expect("the group");

    let retained = revoke_group(&server, &replicated(400), &path, false).await.unwrap_err();

    assert!(s3lite_errkit::has(&retained, &IamRevisionError::RevocationRetained), "{retained:#}");
    let stored = revision(&server, &path).await;
    assert!(!stored.deleted && stored.revoked_before.is_equal(&at(400)));
    let too_late = revoke_group(&server, &replicated(300), &path, false).await.unwrap_err();
    assert!(is(&too_late, IamRevisionError::StaleUpdate), "a revocation older than the boundary is refused: {too_late:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_record_that_cannot_be_read_fails_its_revocation() {
    let server = TestServer::start("rev-group-damaged").await;
    let path = get_group_info_path("broken");
    store_raw(&server, &path, br#"{"version":"not a number"}"#).await;

    let failed = revoke_group(&server, &Ctx::background(), &path, true).await.unwrap_err();

    assert!(!s3lite_errkit::has(&failed, &IamError::GroupNotEmpty), "{failed:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_credential_that_was_revoked_cannot_come_back_and_a_late_deletion_is_ordered_after_its_creation() {
    let server = TestServer::start("rev-sts").await;
    let revoked = get_user_identity_path("sts-gone", STS_USER);
    revoke_user(&server, &Ctx::background(), &revoked).await.expect("the revocation");
    let comeback = save(&server, &replicated(100), &revoked, &mut identity("sts-gone", at(100))).await.unwrap_err();
    assert!(is(&comeback, IamRevisionError::StaleUpdate), "{comeback:#}");

    let created = get_user_identity_path("sts-live", STS_USER);
    save(&server, &replicated(200), &created, &mut identity("sts-live", at(200))).await.expect("the credential");
    let mut deletion = UserIdentity { version: 1, deleted: true, ..Default::default() };
    save(&server, &replicated(100), &created, &mut deletion).await.expect("a delayed deletion wins over the creation it predates");
    let stored = revision(&server, &created).await;
    assert!(stored.deleted && stored.timestamp().is_equal(&at(200)), "the deletion is ordered after the creation");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_deletion_of_a_temporary_credential_carries_its_expiry() {
    let server = TestServer::start("rev-sts-expiry").await;
    let path = get_user_identity_path("sts-expiring", STS_USER);
    let mut live = identity("sts-expiring", at(10));
    live.expires_at = Timestamp(chrono::Utc::now() + chrono::Duration::hours(2));
    save(&server, &replicated(10), &path, &mut live).await.expect("the credential");

    let mut deletion = UserIdentity { version: 1, deleted: true, ..Default::default() };
    save(&server, &Ctx::background(), &path, &mut deletion).await.expect("the deletion");

    let stored = revision(&server, &path).await;
    assert!(stored.deleted && stored.expires_at.is_equal(&live.expires_at), "the tombstone is kept until the token expires");
}

fn mapping(updated_at: Timestamp) -> MappedPolicy {
    MappedPolicy { version: 1, policies: "readonly".to_string(), updated_at, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_policy_mapping_is_stored_below_a_live_parent_and_newer_than_its_revocation() {
    let server = TestServer::start("rev-mapping").await;
    let ctx = Ctx::background();
    for user in ["grace", "heidi"] {
        let mut parent = identity(user, at(10));
        parent.revoked_before = at(700);
        save(&server, &ctx, &get_user_identity_path(user, REG_USER), &mut parent).await.expect("the parent");
    }

    let local = get_mapped_policy_path("grace", REG_USER, false);
    save(&server, &ctx, &local, &mut mapping(at(600))).await.expect("a local mapping is moved after the revocation");
    assert!(revision(&server, &local).await.timestamp().is_equal(&(at(700) + Duration::from_nanos(1))));

    let late = get_mapped_policy_path("heidi", REG_USER, false);
    let stale = save(&server, &replicated(650), &late, &mut mapping(at(650))).await.unwrap_err();
    assert!(is(&stale, IamRevisionError::StaleUpdate), "a replicated mapping from before the revocation is refused: {stale:#}");

    let orphan = get_mapped_policy_path("nobody-revoked", REG_USER, false);
    revoke_user(&server, &ctx, &get_user_identity_path("nobody-revoked", REG_USER)).await.expect("the revocation");
    let gone = save(&server, &ctx, &orphan, &mut mapping(at(800))).await.unwrap_err();
    assert!(is(&gone, IamRevisionError::StaleUpdate), "{gone:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mapping_without_a_parent_path_is_stored_as_it_is() {
    let server = TestServer::start("rev-mapping-free").await;
    let path = "config/iam/policydb/unknown-kind/entry.json";

    save(&server, &Ctx::background(), path, &mut mapping(at(5))).await.expect("a mapping of no known parent");

    assert!(revision(&server, path).await.timestamp().is_equal(&at(5)));
}
