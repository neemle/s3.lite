//! Action name tables, validity, matching, condition keys and ActionSet.
use s3lite_kernel::domain::kernel::set;
use s3lite_policy::domain::policy::{
    ALL_ACTIONS, ALL_ADMIN_ACTIONS, ALL_S3_TABLES_ACTIONS, ActionConditionKeyMap, ActionSet,
    CONFIG_UPDATE_ADMIN_ACTION, DELETE_OBJECT_ACTION, GET_OBJECT_ACTION, GET_OBJECT_VERSION_ACTION,
    HEAL_ADMIN_ACTION, IAM_ACTION_CONDITION_KEY_MAP, LIST_BUCKET_ACTION, PUT_OBJECT_ACTION,
    STSAction, TableAction, VECTORS_ACTION_CONDITION_KEY_MAP, VectorsAction, admin_action_keys,
    kms_action_is_valid, new_action_set, sts_action_keys, table_action_keys, vectors_action_keys,
};
use s3lite_policy::domain::policy::condition::{AWS_SOURCE_IP, S3_PREFIX, S3_TABLES_TABLE_NAME, S3_VERSION_ID};
use base64::Engine as _;
use std::fmt::Write as _;
use std::collections::BTreeSet;

#[test]
fn s3_action_validity_and_wildcards() {
    assert!(GET_OBJECT_ACTION.is_valid());
    assert!(ALL_ACTIONS.is_valid());
    assert!(Action("s3:Get*").is_valid(), "a pattern that matches a supported action is valid");
    assert!(Action("s3:?etObject").is_valid());
    assert!(!Action("s3:Bogus").is_valid());
    assert!(!Action("").is_valid());
    assert!(!Action("admin:Heal").is_valid());
}

#[test]
fn action_match_is_a_wildcard_match_of_the_pattern() {
    assert!(Action("s3:Get*").match_(GET_OBJECT_ACTION));
    assert!(ALL_ACTIONS.match_(PUT_OBJECT_ACTION));
    assert!(!Action("s3:Get*").match_(PUT_OBJECT_ACTION));
    assert!(Action("s3:GetObject").match_(GET_OBJECT_ACTION));
    assert!(AdminAction("admin:*").match_(HEAL_ADMIN_ACTION));
    assert!(!AdminAction("admin:Heal").match_(CONFIG_UPDATE_ADMIN_ACTION));
}

#[test]
fn admin_action_validity_follows_the_prefix_rule() {
    assert!(HEAL_ADMIN_ACTION.is_valid());
    assert!(ALL_ADMIN_ACTIONS.is_valid());
    assert!(AdminAction("admin:Hea*").is_valid());
    assert!(AdminAction("admin:Heal*").is_valid(), "head longer than the prefix");
    assert!(AdminAction("*").is_valid(), "an empty head can still match");
    assert!(AdminAction("adm*").is_valid(), "a head shorter than the prefix");
    assert!(!AdminAction("admin:Bogus").is_valid());
    assert!(!AdminAction("admin:Bogus*").is_valid());
    assert!(!AdminAction("s3:*").is_valid());
    assert!(!AdminAction("x*").is_valid());
    assert!(!AdminAction("").is_valid());
}

#[test]
fn admin_has_resource_only_for_bucket_scoped_actions() {
    assert!(HEAL_ADMIN_ACTION.has_resource());
    assert!(AdminAction("admin:SetBucketQuota").has_resource());
    assert!(ALL_ADMIN_ACTIONS.has_resource(), "the admin wildcard covers the bucket scoped actions");
    assert!(AdminAction("admin:Hea?").has_resource());
    assert!(!CONFIG_UPDATE_ADMIN_ACTION.has_resource());
    assert!(!AdminAction("admin:Conf*").has_resource());
    assert!(!AdminAction("admin:NoSuch").has_resource());
}

#[test]
fn kms_sts_table_and_vectors_validity() {
    assert!(kms_action_is_valid("kms:CreateKey"));
    assert!(kms_action_is_valid("kms:*"));
    assert!(!kms_action_is_valid("kms:Bogus"));
    assert!(STSAction(Action("sts:AssumeRole")).is_valid());
    assert!(!STSAction(GET_OBJECT_ACTION).is_valid());
    assert!(TableAction(Action("s3tables:CreateTable")).is_valid());
    assert!(!TableAction(GET_OBJECT_ACTION).is_valid());
    assert!(VectorsAction(Action("s3vectors:PutVectors")).is_valid());
    assert!(!VectorsAction(GET_OBJECT_ACTION).is_valid());
}

#[test]
fn condition_key_maps_per_action() {
    let get = IAM_ACTION_CONDITION_KEY_MAP.lookup(GET_OBJECT_ACTION);
    assert!(get.match_(&AWS_SOURCE_IP.to_key()), "common keys apply to every action");
    assert!(get.match_(&S3_VERSION_ID.to_key()), "GetObject takes the version id");
    assert!(!get.match_(&S3_PREFIX.to_key()), "prefix is a listing key");
    let list = IAM_ACTION_CONDITION_KEY_MAP.lookup(LIST_BUCKET_ACTION);
    assert!(list.match_(&S3_PREFIX.to_key()));
    let all = IAM_ACTION_CONDITION_KEY_MAP.lookup(ALL_ACTIONS);
    assert!(all.match_(&S3_PREFIX.to_key()) && all.match_(&S3_VERSION_ID.to_key()) && all.match_(&AWS_SOURCE_IP.to_key()));
    // a pattern action picks up every entry it matches
    let wild = IAM_ACTION_CONDITION_KEY_MAP.lookup(Action("s3:List*"));
    assert!(wild.match_(&S3_PREFIX.to_key()));
    // an unknown action only has the common keys
    let unknown = IAM_ACTION_CONDITION_KEY_MAP.lookup(Action("zzz:Nothing"));
    assert!(unknown.match_(&AWS_SOURCE_IP.to_key()));
    assert!(!unknown.match_(&S3_PREFIX.to_key()));
}

#[test]
fn per_namespace_key_lookups() {
    assert!(!admin_action_keys("admin:Heal").is_blank());
    assert!(admin_action_keys("admin:Heal").match_(&AWS_SOURCE_IP.to_key()));
    assert!(admin_action_keys("admin:Nothing").is_blank());
    assert!(!sts_action_keys("sts:AssumeRole").is_blank());
    assert!(sts_action_keys("sts:Nothing").is_blank());
    let table = table_action_keys(Action("s3tables:CreateTable"));
    assert!(table.match_(&S3_TABLES_TABLE_NAME.to_key()));
    assert!(table_action_keys(Action("s3tables:Nothing")).is_blank());
    let vectors = vectors_action_keys(Action("s3vectors:PutVectors"));
    assert!(vectors.match_(&AWS_SOURCE_IP.to_key()));
    assert!(vectors_action_keys(Action("s3vectors:Nothing")).is_blank());
    assert!(VECTORS_ACTION_CONDITION_KEY_MAP.contains_key(&Action("s3vectors:PutVectors")));
    let map = ActionConditionKeyMap::default();
    assert!(map.lookup(GET_OBJECT_ACTION).match_(&AWS_SOURCE_IP.to_key()), "an empty map still yields the common keys");
}

#[test]
fn action_set_operations() {
    let mut set = ActionSet::default();
    assert!(set.is_empty() && set.is_blank());
    set.add_entry(GET_OBJECT_ACTION);
    set.add_entry(PUT_OBJECT_ACTION);
    assert!(!set.is_empty());
    assert!(set.includes(GET_OBJECT_ACTION));
    assert!(!set.includes(DELETE_OBJECT_ACTION));
    assert_eq!(set.string(), "[s3:GetObject s3:PutObject]");
    assert_eq!(set.to_slice(), vec![GET_OBJECT_ACTION, PUT_OBJECT_ACTION]);

    let other = new_action_set([PUT_OBJECT_ACTION, DELETE_OBJECT_ACTION]);
    assert_eq!(set.intersection(&other), new_action_set(PUT_OBJECT_ACTION));
    assert!(!set.equals(&other));
    assert!(set.equals(&new_action_set([PUT_OBJECT_ACTION, GET_OBJECT_ACTION])));

    let by_ref: Vec<Action> = (&set).into_iter().copied().collect();
    assert_eq!(by_ref, vec![GET_OBJECT_ACTION, PUT_OBJECT_ACTION]);
    let owned: BTreeSet<Action> = set.clone().into_iter().collect();
    assert_eq!(owned.len(), 2);
    set.remove(&GET_OBJECT_ACTION); // DerefMut to the BTreeSet
    assert_eq!(set.len(), 1);
}

#[test]
fn action_set_match_uses_wildcards_and_implicit_actions() {
    assert!(new_action_set(Action("s3:Get*")).match_(GET_OBJECT_ACTION));
    assert!(!new_action_set(Action("s3:Get*")).match_(PUT_OBJECT_ACTION));
    assert!(new_action_set(ALL_ACTIONS).match_(DELETE_OBJECT_ACTION));
    // s3:GetObjectVersion implicitly allows s3:GetObject
    assert!(new_action_set(GET_OBJECT_VERSION_ACTION).match_(GET_OBJECT_ACTION));
    assert!(!new_action_set(GET_OBJECT_ACTION).match_(GET_OBJECT_VERSION_ACTION), "implicit grants are one way");
    // s3tables:* implicitly allows the data path actions
    assert!(new_action_set(ALL_S3_TABLES_ACTIONS).match_(PUT_OBJECT_ACTION));
    assert!(new_action_set(Action("s3tables:CreateWarehouse")).match_(Action("s3tables:CreateTableBucket")));
    assert!(!ActionSet::default().match_(GET_OBJECT_ACTION));
}
