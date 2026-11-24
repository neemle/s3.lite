use super::*;
use std::time::Duration;

fn after(base: &Timestamp, seconds: u64) -> Timestamp {
    base.clone() + Duration::from_secs(seconds)
}

fn issued(claim: Option<&Timestamp>) -> auth::Credentials {
    let mut credentials = auth::Credentials::default();
    if let Some(issued_at) = claim {
        credentials.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::Value::String(issued_at.to_rfc3339_nano()));
    }
    credentials
}

#[test]
fn a_credential_survives_a_revocation_only_when_it_proves_that_it_was_issued_after_it() {
    let boundary = Timestamp::now();
    assert!(iam_credential_survives_revocation(&issued(None), Timestamp::default()), "nothing was revoked");
    assert!(!iam_credential_survives_revocation(&issued(None), boundary.clone()), "a credential that proves nothing does not survive");
    let mut garbled = auth::Credentials::default();
    garbled.claims.insert(IAM_PARENT_REVOCATION_CLAIM.to_string(), serde_json::json!("yesterday"));
    assert!(!iam_credential_survives_revocation(&garbled, boundary.clone()));
    assert!(!iam_credential_survives_revocation(&issued(Some(&Timestamp::from_unix(boundary.timestamp() - 5, 0).unwrap())), boundary.clone()), "issued before the revocation");
    assert!(iam_credential_survives_revocation(&issued(Some(&after(&boundary, 5))), boundary.clone()));
}

#[test]
fn the_children_of_a_parent_that_was_revoked_by_a_peer_are_deleted_unless_they_were_issued_after_it() {
    let at = Timestamp::now();
    let ctx = Ctx::background();
    let survivor = UserIdentity { credentials: issued(Some(&after(&at, 5))), ..Default::default() };
    let old = UserIdentity { credentials: issued(None), updated_at: after(&at, 9), ..Default::default() };

    // a deletion that is no replication deletes every child, with the context it has
    assert!(iam_child_deletion_context(ctx.clone(), &old).1);
    let replicated = with_iam_replication_time(&ctx, at.clone());
    assert!(!iam_child_deletion_context(replicated.clone(), &survivor).1, "a child issued after the revocation is kept");
    let (moved, deleted) = iam_child_deletion_context(replicated.clone(), &old);
    assert!(deleted);
    assert_eq!(iam_replication_time(&moved).0, old.updated_at, "a child that a peer edited later is deleted at the time of its edit");
    let unedited = UserIdentity { credentials: issued(None), updated_at: after(&at, 0), ..Default::default() };
    let (same, deleted) = iam_child_deletion_context(replicated, &unedited);
    assert!(deleted && iam_replication_time(&same).0 == at);
    // a replicated deletion at no time deletes the child, whoever issued it
    let (_, deleted) = iam_child_deletion_context(with_iam_replication_time(&ctx, Timestamp::default()), &survivor);
    assert!(deleted);
}

#[test]
fn the_time_of_a_record_is_written_into_the_kind_of_record_it_is() {
    let stamp = Timestamp::now();
    let mut identity = UserIdentity::default();
    set_iam_record_updated_at(&mut identity, &stamp);
    assert_eq!(identity.updated_at, stamp);
    let mut group = GroupInfo::default();
    set_iam_record_updated_at(&mut group, &stamp);
    assert_eq!(group.updated_at, stamp);
    let mut mapping = MappedPolicy::default();
    set_iam_record_updated_at(&mut mapping, &stamp);
    assert_eq!(mapping.updated_at, stamp);
    let mut document = PolicyDoc::default();
    set_iam_record_updated_at(&mut document, &stamp);
    assert_eq!(document.update_date, stamp);
    let mut other = 7u32;
    set_iam_record_updated_at(&mut other, &stamp);
    assert_eq!(other, 7, "a record of another kind has no time");
}
