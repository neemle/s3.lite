//! Action name tables, validity, matching, condition keys and ActionSet.
use s3lite_policy::domain::policy::condition::*;
use s3lite_policy::domain::policy::*;
use std::collections::BTreeSet;

#[test]
fn s3_action_validity_and_wildcards() {
    assert!(GetObjectAction.IsValid());
    assert!(AllActions.IsValid());
    assert!(Action("s3:Get*").IsValid(), "a pattern that matches a supported action is valid");
    assert!(Action("s3:?etObject").IsValid());
    assert!(!Action("s3:Bogus").IsValid());
    assert!(!Action("").IsValid());
    assert!(!Action("admin:Heal").IsValid());
}

#[test]
fn action_match_is_a_wildcard_match_of_the_pattern() {
    assert!(Action("s3:Get*").Match(GetObjectAction));
    assert!(AllActions.Match(PutObjectAction));
    assert!(!Action("s3:Get*").Match(PutObjectAction));
    assert!(Action("s3:GetObject").Match(GetObjectAction));
    assert!(AdminAction("admin:*").Match(HealAdminAction));
    assert!(!AdminAction("admin:Heal").Match(ConfigUpdateAdminAction));
}

#[test]
fn admin_action_validity_follows_the_prefix_rule() {
    assert!(HealAdminAction.IsValid());
    assert!(AllAdminActions.IsValid());
    assert!(AdminAction("admin:Hea*").IsValid());
    assert!(AdminAction("admin:Heal*").IsValid(), "head longer than the prefix");
    assert!(AdminAction("*").IsValid(), "an empty head can still match");
    assert!(AdminAction("adm*").IsValid(), "a head shorter than the prefix");
    assert!(!AdminAction("admin:Bogus").IsValid());
    assert!(!AdminAction("admin:Bogus*").IsValid());
    assert!(!AdminAction("s3:*").IsValid());
    assert!(!AdminAction("x*").IsValid());
    assert!(!AdminAction("").IsValid());
}

#[test]
fn admin_has_resource_only_for_bucket_scoped_actions() {
    assert!(HealAdminAction.HasResource());
    assert!(AdminAction("admin:SetBucketQuota").HasResource());
    assert!(AllAdminActions.HasResource(), "the admin wildcard covers the bucket scoped actions");
    assert!(AdminAction("admin:Hea?").HasResource());
    assert!(!ConfigUpdateAdminAction.HasResource());
    assert!(!AdminAction("admin:Conf*").HasResource());
    assert!(!AdminAction("admin:NoSuch").HasResource());
}

#[test]
fn kms_sts_table_and_vectors_validity() {
    assert!(KMSActionIsValid("kms:CreateKey"));
    assert!(KMSActionIsValid("kms:*"));
    assert!(!KMSActionIsValid("kms:Bogus"));
    assert!(STSAction(AssumeRoleAction).IsValid());
    assert!(!STSAction(GetObjectAction).IsValid());
    assert!(TableAction(Action("s3tables:CreateTable")).IsValid());
    assert!(!TableAction(GetObjectAction).IsValid());
    assert!(VectorsAction(Action("s3vectors:PutVectors")).IsValid());
    assert!(!VectorsAction(GetObjectAction).IsValid());
}

#[test]
fn condition_key_maps_per_action() {
    let get = IAMActionConditionKeyMap.Lookup(GetObjectAction);
    assert!(get.Match(&AWSSourceIP.ToKey()), "common keys apply to every action");
    assert!(get.Match(&S3VersionID.ToKey()), "GetObject takes the version id");
    assert!(!get.Match(&S3Prefix.ToKey()), "prefix is a listing key");
    let list = IAMActionConditionKeyMap.Lookup(ListBucketAction);
    assert!(list.Match(&S3Prefix.ToKey()));
    let all = IAMActionConditionKeyMap.Lookup(AllActions);
    assert!(all.Match(&S3Prefix.ToKey()) && all.Match(&S3VersionID.ToKey()) && all.Match(&AWSSourceIP.ToKey()));
    // a pattern action picks up every entry it matches
    let wild = IAMActionConditionKeyMap.Lookup(Action("s3:List*"));
    assert!(wild.Match(&S3Prefix.ToKey()));
    // an unknown action only has the common keys
    let unknown = IAMActionConditionKeyMap.Lookup(Action("zzz:Nothing"));
    assert!(unknown.Match(&AWSSourceIP.ToKey()));
    assert!(!unknown.Match(&S3Prefix.ToKey()));
}

#[test]
fn per_namespace_key_lookups() {
    assert!(!admin_action_keys("admin:Heal").IsEmpty());
    assert!(admin_action_keys("admin:Heal").Match(&AWSSourceIP.ToKey()));
    assert!(admin_action_keys("admin:Nothing").IsEmpty());
    assert!(!sts_action_keys("sts:AssumeRole").IsEmpty());
    assert!(sts_action_keys("sts:Nothing").IsEmpty());
    let table = table_action_keys(Action("s3tables:CreateTable"));
    assert!(table.Match(&S3TablesTableName.ToKey()));
    assert!(table_action_keys(Action("s3tables:Nothing")).IsEmpty());
    let vectors = vectors_action_keys(Action("s3vectors:PutVectors"));
    assert!(vectors.Match(&AWSSourceIP.ToKey()));
    assert!(vectors_action_keys(Action("s3vectors:Nothing")).IsEmpty());
    assert!(VectorsActionConditionKeyMap.contains_key(&Action("s3vectors:PutVectors")));
    let map = ActionConditionKeyMap::default();
    assert!(map.Lookup(GetObjectAction).Match(&AWSSourceIP.ToKey()), "an empty map still yields the common keys");
}

#[test]
fn action_set_operations() {
    let mut set = ActionSet::default();
    assert!(set.is_empty() && set.IsEmpty());
    set.Add(GetObjectAction);
    set.Add(PutObjectAction);
    assert!(!set.is_empty());
    assert!(set.Contains(GetObjectAction));
    assert!(!set.Contains(DeleteObjectAction));
    assert_eq!(set.String(), "[s3:GetObject s3:PutObject]");
    assert_eq!(set.ToSlice(), vec![GetObjectAction, PutObjectAction]);
    assert_eq!(set.Clone(), set);

    let other = NewActionSet([PutObjectAction, DeleteObjectAction]);
    assert_eq!(set.Intersection(&other), NewActionSet(PutObjectAction));
    assert!(!set.Equals(&other));
    assert!(set.Equals(&NewActionSet([PutObjectAction, GetObjectAction])));

    let by_ref: Vec<Action> = (&set).into_iter().copied().collect();
    assert_eq!(by_ref, vec![GetObjectAction, PutObjectAction]);
    let owned: BTreeSet<Action> = set.clone().into_iter().collect();
    assert_eq!(owned.len(), 2);
    set.remove(&GetObjectAction); // DerefMut to the BTreeSet
    assert_eq!(set.len(), 1);
}

#[test]
fn action_set_match_uses_wildcards_and_implicit_actions() {
    assert!(NewActionSet(Action("s3:Get*")).Match(GetObjectAction));
    assert!(!NewActionSet(Action("s3:Get*")).Match(PutObjectAction));
    assert!(NewActionSet(AllActions).Match(DeleteObjectAction));
    // s3:GetObjectVersion implicitly allows s3:GetObject
    assert!(NewActionSet(GetObjectVersionAction).Match(GetObjectAction));
    assert!(!NewActionSet(GetObjectAction).Match(GetObjectVersionAction), "implicit grants are one way");
    // s3tables:* implicitly allows the data path actions
    assert!(NewActionSet(AllS3TablesActions).Match(PutObjectAction));
    assert!(NewActionSet(Action("s3tables:CreateWarehouse")).Match(Action("s3tables:CreateTableBucket")));
    assert!(!ActionSet::default().Match(GetObjectAction));
}
