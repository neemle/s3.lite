use s3lite_ports::ports::{iam::MappedPolicyKey, object::ObjectLayer};
use std::{collections::HashMap, sync::Arc, time::Duration};

mod site_group_member_tests;
mod iam_without_key_tests;
mod site_replicator_tests;
mod unavailable_key_children_tests;

use site_group_member_tests::SiteGroupMember;
use iam_without_key_tests::IamWithoutReplicatorKey;
