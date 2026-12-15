use super::*;
use s3lite_types::domain::types::RequestError;
use std::any::Any;

// A name that a write refuses may hold a record that is stored already: every kind of removal can
// take it away, and none of them creates a record that is not there.

const REFUSED: &str = "team/ ../reader";

type Item = Box<dyn Any + Send + Sync>;

async fn refused_when_absent(storage: &IAMObjectStore, path: &str, mut item: Item, what: &str) {
    let target = IamRevisionTarget { path, opts: Vec::new() };
    let outcome = save_iam_revision(&storage.auth, &Ctx::background(), storage, target, &mut *item).await;
    let error = outcome.expect_err(what);
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{what}: {error:#}");
}

async fn written_when_stored(storage: &IAMObjectStore, path: &str, mut item: Item, what: &str) {
    let target = IamRevisionTarget { path, opts: Vec::new() };
    let outcome = save_iam_revision(&storage.auth, &Ctx::background(), storage, target, &mut *item).await;
    outcome.expect(what);
}

fn removals_of_a_user() -> Vec<(&'static str, Item)> {
    vec![
        ("user revocation", Box::new(IamUserRevocation::default())),
        ("expiry", Box::new(IamExpireIdentity {})),
    ]
}

fn removals_of_a_group() -> Vec<(&'static str, Item)> {
    vec![
        ("group revocation", Box::new(IamGroupRevocation::default())),
        ("group tombstone", Box::new(GroupInfo { version: 1, deleted: true, ..Default::default() })),
    ]
}

fn mapping_tombstone() -> Item {
    Box::new(MappedPolicy { version: 1, deleted: true, ..Default::default() })
}

#[tokio::test]
async fn no_kind_of_removal_creates_a_record_of_a_refused_name() {
    let (storage, objects) = local_objects();
    let user = get_user_identity_path(REFUSED, REG_USER);
    let group = get_group_info_path(REFUSED);
    let mapping = get_mapped_policy_path(REFUSED, REG_USER, false);

    for (what, item) in removals_of_a_user() {
        refused_when_absent(&storage, &user, item, what).await;
    }
    for (what, item) in removals_of_a_group() {
        refused_when_absent(&storage, &group, item, what).await;
    }
    refused_when_absent(&storage, &mapping, mapping_tombstone(), "mapping tombstone").await;

    for path in [&user, &group, &mapping] {
        assert!(objects.record(path).is_none(), "{path}");
    }
}

#[tokio::test]
async fn every_kind_of_removal_reaches_a_stored_record_of_a_refused_name() {
    let ctx = Ctx::background();
    let user = get_user_identity_path(REFUSED, REG_USER);
    let group = get_group_info_path(REFUSED);
    let mapping = get_mapped_policy_path(REFUSED, REG_USER, false);
    let secret = auth::generate_credentials().1;
    let identity = new_user_identity(auth::create_credentials("reader", &secret).unwrap());

    for (what, item) in removals_of_a_user() {
        let (storage, _objects) = local_objects();
        storage.save_iam_config(&ctx, &identity, &user, Vec::new()).await.unwrap();
        written_when_stored(&storage, &user, item, what).await;
    }
    for (what, item) in removals_of_a_group() {
        let (storage, _objects) = local_objects();
        let stored = GroupInfo { version: 1, ..Default::default() };
        storage.save_iam_config(&ctx, &stored, &group, Vec::new()).await.unwrap();
        written_when_stored(&storage, &group, item, what).await;
    }
    let (storage, _objects) = local_objects();
    let stored = MappedPolicy { version: 1, ..Default::default() };
    storage.save_iam_config(&ctx, &stored, &mapping, Vec::new()).await.unwrap();
    written_when_stored(&storage, &mapping, mapping_tombstone(), "mapping tombstone").await;
}
