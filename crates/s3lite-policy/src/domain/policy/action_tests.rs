use super::condition::{AWS_SOURCE_IP, S3_PREFIX, parse_key};
use super::types::{canonical_header_key, wire_to_lower, path_clean};
use super::*;

#[test]
fn action_patterns_select_only_supported_operations_in_their_namespace() {
    let reads = Action::from("s3:GetObj*");
    assert!(reads.is_valid());
    assert!(reads.is_object_action());
    assert!(reads.match_(GET_OBJECT_ACTION));
    assert!(!reads.match_(LIST_BUCKET_ACTION));
    assert!(!LIST_BUCKET_ACTION.is_object_action());
    assert!(!Action::from("s3:ArchiveObject*").is_valid());

    let quota = AdminAction::from("admin:GetBucketQuota");
    assert!(quota.is_valid());
    assert!(quota.has_resource());
    assert!(!AdminAction::from("admin:ServerInfo").has_resource());
    assert!(AdminAction::from("admin:GetBucket*").has_resource());
    assert!(!AdminAction::from("admin:Server*").has_resource());
    assert!(AdminAction::from("adm*:GetBucketQuota").is_valid());
    assert!(AdminAction::from("admin:GetBucketQuot?").match_(quota));
    assert!(AdminAction::from("admin:GetBucketQuot?").is_valid());
    assert!(!AdminAction::from("admin:ArchiveBucket").is_valid());
    assert!(!AdminAction::from("admin:Archive*").is_valid());
    assert!(!AdminAction::from("s3:Get*").is_valid());
    assert_eq!(Action::from(quota).to_string(), "admin:GetBucketQuota");
    assert_eq!(serde_json::to_string(&quota).unwrap(), r#""admin:GetBucketQuota""#);
}

#[test]
fn services_recognize_their_own_action_and_condition_key_sets() {
    let namespace = Action::from("s3tables:CreateNamespace");
    let vectors = Action::from("s3vectors:ListVectorBuckets");
    let assume_role = Action::from("sts:AssumeRoleWithWebIdentity");
    assert!(TableAction(namespace).is_valid());
    assert!(!TableAction(GET_OBJECT_ACTION).is_valid());
    assert!(VectorsAction(vectors).is_valid());
    assert!(!VectorsAction(namespace).is_valid());
    assert!(STSAction(assume_role).is_valid());
    assert!(!STSAction(LIST_BUCKET_ACTION).is_valid());
    assert!(kms_action_is_valid("kms:CreateKey"));
    assert!(!kms_action_is_valid("admin:CreateUser"));

    assert!(admin_action_keys("admin:Heal").includes(&AWS_SOURCE_IP.to_key()));
    assert!(admin_action_keys("s3:GetObject").is_blank());
    assert!(sts_action_keys(assume_role.0).includes(&parse_key("sts:DurationSeconds").unwrap()));
    assert!(sts_action_keys("s3:ListBucket").is_blank());
    assert!(table_action_keys(namespace).includes(&parse_key("s3tables:namespace").unwrap()));
    assert!(table_action_keys(vectors).is_blank());
    assert!(vectors_action_keys(vectors).includes(&AWS_SOURCE_IP.to_key()));
    assert!(vectors_action_keys(namespace).is_blank());

    let list = IAM_ACTION_CONDITION_KEY_MAP.lookup(LIST_BUCKET_ACTION);
    assert!(list.includes(&AWS_SOURCE_IP.to_key()));
    assert!(list.includes(&S3_PREFIX.to_key()));
    let get = IAM_ACTION_CONDITION_KEY_MAP.lookup(GET_OBJECT_ACTION);
    assert!(!get.includes(&S3_PREFIX.to_key()));
    assert!(
        IAM_ACTION_CONDITION_KEY_MAP
            .lookup(ALL_ACTIONS)
            .includes(&S3_PREFIX.to_key())
    );
}

#[test]
fn action_sets_sort_deduplicate_and_apply_the_declared_implicit_permissions() {
    let mut actions = new_action_set(GET_OBJECT_VERSION_ACTION);
    assert!(actions.match_(GET_OBJECT_ACTION));
    assert!(!actions.includes(GET_OBJECT_ACTION));
    assert!(!actions.match_(LIST_BUCKET_ACTION));
    actions.add_entry(GET_OBJECT_VERSION_ACTION);
    assert!(actions.insert(LIST_BUCKET_ACTION));
    assert!(actions.match_(LIST_BUCKET_ACTION));
    assert_eq!(actions.len(), 2);
    assert!(!actions.is_blank() && !actions.is_empty());
    assert_eq!(actions.to_slice(), [GET_OBJECT_VERSION_ACTION, LIST_BUCKET_ACTION]);
    assert_eq!(actions.string(), "[s3:GetObjectVersion s3:ListBucket]");
    assert_eq!((&actions).into_iter().copied().collect::<Vec<_>>(), actions.to_slice());
    assert_eq!(actions.clone().into_iter().collect::<Vec<_>>(), actions.to_slice());
    assert!(actions.equals(&new_action_set([LIST_BUCKET_ACTION, GET_OBJECT_VERSION_ACTION])));
    assert_eq!(
        actions
            .intersection(&new_action_set([LIST_BUCKET_ACTION, GET_OBJECT_ACTION]))
            .to_slice(),
        [LIST_BUCKET_ACTION]
    );
    assert_eq!(
        new_action_set([AdminAction::from("admin:Heal")]).to_slice(),
        [Action::from("admin:Heal")]
    );
    assert!(actions.ensure_valid().is_ok());
    let invalid = new_action_set([Action::from("s3:ArchiveObject")]);
    assert_eq!(
        invalid.ensure_valid().unwrap_err().to_string(),
        "unsupported action 's3:ArchiveObject'"
    );
}

#[test]
fn the_action_set_codec_accepts_a_single_name_and_writes_sorted_json() {
    let name = serde_json::from_str::<ActionSet>(r#""s3:GetObject""#).unwrap();
    assert!(name.includes(GET_OBJECT_ACTION));
    let actions = serde_json::from_str::<ActionSet>(r#"["s3:ListBucket","s3:GetObject","s3:ListBucket"]"#).unwrap();
    assert_eq!(
        serde_json::to_string(&actions).unwrap(),
        r#"["s3:GetObject","s3:ListBucket"]"#
    );
    let empty = serde_json::from_str::<ActionSet>("null").unwrap();
    assert!(empty.is_empty() && empty.is_blank());
    assert_eq!(
        serde_json::to_string(&empty).unwrap_err().to_string(),
        "empty actions not allowed"
    );
}

#[test]
fn statement_identity_and_effect_keep_their_json_and_decision_values() {
    let id = ID::from("archive-équipe");
    assert!(!id.is_empty() && !id.is_blank());
    assert!(id.is_valid());
    assert_eq!(id.string(), "archive-équipe");
    assert_eq!(id.to_string(), "archive-équipe");
    assert!(id.eq("archive-équipe"));
    assert_eq!(id, "archive-équipe");
    assert_eq!(id, String::from("archive-équipe"));
    assert_eq!(id, ID::from(String::from("archive-équipe")));
    assert!(ID::default().is_empty() && ID::default().is_blank());

    let allow = serde_json::from_str::<Effect>(r#""Allow""#).unwrap();
    let deny = Effect::from("Deny");
    assert_eq!(allow.string(), "Allow");
    assert_eq!(deny.to_string(), "Deny");
    assert!(allow.is_valid() && deny.is_valid());
    assert!(!Effect::default().is_valid());
    assert!(allow.is_allowed(true));
    assert!(!allow.is_allowed(false));
    assert!(!deny.is_allowed(true));
    assert!(deny.is_allowed(false));
    assert_eq!(serde_json::to_string(&deny).unwrap(), r#""Deny""#);
    let policy_error = errorf("invalid statement");
    let typed = policy_error.downcast_ref::<Error>().unwrap();
    assert_eq!(typed.error(), "invalid statement");
    assert_eq!(typed.unwrap(), "invalid statement");
    assert_eq!(policy_error.to_string(), "invalid statement");
}

#[test]
fn path_and_header_normalization_keep_policy_matching_consistent() {
    assert_eq!(path_clean(""), ".");
    assert_eq!(path_clean("logs/./2026/../latest"), "logs/latest");
    assert_eq!(path_clean("logs/.."), ".");
    assert_eq!(path_clean("../..//reports"), "../../reports");
    assert_eq!(path_clean("/../../logs"), "/logs");
    assert_eq!(canonical_header_key("x-amz-META-team"), "X-Amz-Meta-Team");
    assert_eq!(canonical_header_key("x-meta bad"), "x-meta bad");
    assert_eq!(wire_to_lower("İAM-ÉQUIPE"), "iam-équipe");
}
