use super::*;
use crate::{IAM_USER_BOUNDARY_TYPE, IamUserBoundary, admin_types};
use s3lite_time::Timestamp;

fn disconnected_peer() -> SiteClient {
    let (stream, remote) = tokio::io::duplex(1024);
    drop(remote);
    let rpc = s3lite_sitepb::over(stream, "unit-site-user", "unit-site-key").unwrap();
    SiteClient::from_rpc(rpc, "https://peer.example".into())
}

fn revocation(user: &str, revision: i64) -> IamReplicationItem {
    let updated_at = Timestamp::from_secs_nanos(revision, 0);
    IamReplicationItem {
        sriam_item: admin_types::SRIAMItem {
            type_: IAM_USER_BOUNDARY_TYPE.into(),
            updated_at,
            ..Default::default()
        },
        user_revocation: Some(IamUserBoundary {
            user: user.into(),
            ..Default::default()
        }),
        revoked_before: updated_at,
        ..Default::default()
    }
}

#[tokio::test]
async fn replay_keeps_current_acknowledgements_and_resends_newer_revocation_boundaries() {
    let site = SiteReplicationSys::default();
    let items = [revocation("analyst", 20), revocation("auditor", 25)];
    let acknowledged = iam_replication_marker(&items[0]);
    let previous = iam_replication_marker(&revocation("auditor", 10));
    let gone = iam_replication_marker(&revocation("former-user", 15));
    let known_revisions = items
        .iter()
        .map(|item| {
            let (path, _) = iam_replication_marker(item);
            (
                path,
                IamRevision {
                    updated_at: item.updated_at,
                    revoked_before: item.revoked_before,
                    ..Default::default()
                },
            )
        })
        .collect();
    let mut progress = IamRevisionProgress {
        acknowledged: HashMap::from([acknowledged.clone(), previous, gone.clone()]),
        ..Default::default()
    };
    let replay = PeerReplay {
        site: &site,
        peer_id: "west",
        client: disconnected_peer(),
        items: &items,
        known_revisions: &known_revisions,
    };

    let pending = replay.pending_items(&mut progress);
    assert_eq!(pending.len(), 1);
    assert_eq!(iam_replication_marker(&pending[0]), iam_replication_marker(&items[1]));
    assert_eq!(progress.acknowledged.get(&acknowledged.0), Some(&acknowledged.1));
    assert!(!progress.acknowledged.contains_key(&gone.0));
}

#[tokio::test]
async fn losing_the_peer_before_it_reports_its_revision_leaves_existing_acknowledgements_unchanged() {
    let site = SiteReplicationSys::default();
    let item = revocation("auditor", 25);
    let previous = iam_replication_marker(&revocation("auditor", 10));
    let progress = IamRevisionProgress {
        acknowledged: HashMap::from([previous.clone()]),
        ..Default::default()
    };
    site.iam_revision_progress.lock().insert("west".into(), progress);
    let (path, _) = iam_replication_marker(&item);
    let known_revisions = HashMap::from([(
        path,
        IamRevision {
            updated_at: item.updated_at,
            revoked_before: item.revoked_before,
            ..Default::default()
        },
    )]);
    let replay = PeerReplay {
        site: &site,
        peer_id: "west",
        client: disconnected_peer(),
        items: &[item],
        known_revisions: &known_revisions,
    };

    let result = tokio::time::timeout(std::time::Duration::from_secs(3), replay.run())
        .await
        .unwrap();
    assert!(result.is_err());
    let progress = site.iam_revision_progress.lock();
    assert_eq!(progress["west"].acknowledged, HashMap::from([previous]));
}
