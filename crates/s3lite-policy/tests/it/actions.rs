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
fn object_actions_are_the_object_scoped_subset() {
    assert!(GetObjectAction.IsObjectAction());
    assert!(GetObjectAction.isObjectAction());
    assert!(PutObjectAction.IsObjectAction());
    assert!(!ListBucketAction.IsObjectAction());
    assert!(!CreateBucketAction.isObjectAction());
    let objects = SupportedObjectActions();
    let all = SupportedActions();
    assert!(objects.contains(&GetObjectAction));
    assert!(objects.iter().all(|a| all.contains(a)), "object actions are a subset of the supported actions");
    assert!(objects.len() < all.len());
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
fn supported_lists_hold_valid_actions() {
    assert!(SupportedActions().contains(&GetObjectAction));
    assert!(SupportedAdminActions().contains(&HealAdminAction));
    assert!(SupportedAdminActions().iter().all(s3lite_policy::domain::policy::AdminAction::IsValid));
    assert!(supportedKMSActions().contains(&AllKMSActions));
    assert!(supportedKMSActions().iter().all(|a| KMSActionIsValid(a.0)));
    assert!(supportedSTSActions().contains(&AssumeRoleAction));
    assert!(supportedSTSActions().iter().all(|a| STSAction(*a).IsValid()));
    assert!(SupportedTableActions().contains(&AllS3TablesActions));
    assert!(SupportedTableActions().iter().all(|a| TableAction(*a).IsValid()));
    assert!(SupportedVectorsActions().contains(&AllS3VectorsActions));
    assert!(SupportedVectorsActions().iter().all(|a| VectorsAction(*a).IsValid()));
    let with_resource = AdminActionsWithResource();
    assert!(with_resource.contains(&HealAdminAction));
    assert!(with_resource.iter().all(|a| a.HasResource() && a.IsValid()));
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
fn action_set_constructors_accept_every_list_shape() {
    let one = NewActionSet(GetObjectAction);
    assert_eq!(one.ToSlice(), vec![GetObjectAction]);
    let admin = NewActionSet(HealAdminAction);
    assert_eq!(admin.ToSlice(), vec![Action("admin:Heal")]);
    assert_eq!(NewActionSet(vec![GetObjectAction, PutObjectAction]).len(), 2);
    let slice: &[Action] = &[GetObjectAction, GetObjectAction];
    assert_eq!(NewActionSet(slice).len(), 1, "duplicates collapse");
    assert_eq!(NewActionSet([GetObjectAction, ListBucketAction]).len(), 2);
    assert_eq!(NewActionSet([HealAdminAction, ConfigUpdateAdminAction]).len(), 2);
    assert_eq!(NewActionSet(vec![HealAdminAction]).len(), 1);
    assert!(NewActionSet(()).IsEmpty());
    let strings = NewActionStrings(&["s3:GetObject", "s3:PutObject"]);
    assert!(strings.Contains(GetObjectAction) && strings.Contains(PutObjectAction));
    let collected: ActionSet = vec![GetObjectAction, ListBucketAction].into_iter().collect();
    assert_eq!(collected.len(), 2);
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

#[test]
fn action_set_validation_reports_the_first_unsupported_action() {
    assert!(NewActionSet([GetObjectAction]).Validate().is_ok());
    let e = NewActionSet(Action("s3:Bogus")).Validate().unwrap_err();
    assert_eq!(e.to_string(), "unsupported action 's3:Bogus'");
    assert!(e.downcast_ref::<Error>().is_some());

    assert!(NewActionSet(HealAdminAction).ValidateAdmin().is_ok());
    assert_eq!(NewActionSet(GetObjectAction).ValidateAdmin().unwrap_err().to_string(), "unsupported admin action 's3:GetObject'");

    assert!(NewActionSet(AssumeRoleAction).ValidateSTS().is_ok());
    assert_eq!(NewActionSet(GetObjectAction).ValidateSTS().unwrap_err().to_string(), "unsupported STS action 's3:GetObject'");

    assert!(NewActionSet(AllKMSActions).ValidateKMS().is_ok());
    assert_eq!(NewActionSet(GetObjectAction).ValidateKMS().unwrap_err().to_string(), "unsupported KMS action 's3:GetObject'");

    assert!(NewActionSet(AllS3TablesActions).ValidateTable().is_ok());
    assert_eq!(NewActionSet(GetObjectAction).ValidateTable().unwrap_err().to_string(), "unsupported table action 's3:GetObject'");

    assert!(NewActionSet(AllS3VectorsActions).ValidateVectors().is_ok());
    assert_eq!(NewActionSet(GetObjectAction).ValidateVectors().unwrap_err().to_string(), "unsupported vectors action 's3:GetObject'");
}
