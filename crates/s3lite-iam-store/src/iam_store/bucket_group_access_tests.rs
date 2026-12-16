use super::*;
use crate::internal::auth;
use s3lite_ports::cmd::iam_cache::new_iam_cache;
use s3lite_types::reloc::iam::{new_group_info, new_policy_doc, new_user_identity};

#[test]
fn a_group_policy_counts_only_for_a_user_with_a_policy_of_its_own() {
    let mut cache = new_iam_cache();
    let credentials = auth::create_credentials("reader", "unit-test-reader-secret").unwrap();
    cache.iam_users_map.insert("reader".into(), new_user_identity(credentials));
    let (group, added) = cache.add_group_members(&Ctx::background(), new_group_info(Vec::new()), &["reader".into()]);
    added.unwrap();
    cache.iam_groups_map.insert("report-team".into(), group.clone());
    cache.update_group_memberships_map("report-team", Some(&group));
    let reports = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::reports"
    }]}"#).unwrap();
    cache.iam_policy_docs_map.insert("reports".into(), new_policy_doc(reports));
    cache.iam_group_policy_map.insert("report-team".into(), new_mapped_policy("reports"));

    assert_eq!(cache.effective_user_groups("reader"), ["report-team"]);
    assert!(IAMStoreSys::bucket_policies_of_user(&cache, "reader", "reports").is_empty(), "a group policy alone lists no user");

    // with a mapping of its own, here to a policy that is not there, the group counts
    cache.iam_user_policy_map.insert("reader".into(), new_mapped_policy("elsewhere"));
    assert!(IAMStoreSys::bucket_policies_of_user(&cache, "reader", "unrelated").is_empty());
    assert_eq!(IAMStoreSys::bucket_policies_of_user(&cache, "reader", "reports"), "reports");
}
