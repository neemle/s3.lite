use crate::domain::policy::condition;
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::bucket_policy::{BPStatement, BucketPolicy};
use crate::domain::policy::gojson::{Dec, JsonErr, K, Node, field_index, go_quote, sprint_node, unmarshal_node};
use crate::domain::policy::policy::Policy;
use crate::domain::policy::principal::{Principal, new_principal};
use crate::domain::policy::resource::{Resource, ResourceSet, parse_resource};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{Action, Effect, ID, intern};
use serde::Deserialize;
use crate::domain::kernel::set;
use serde::de::Deserializer;

pub(super) const STATEMENT_FIELDS: [&str; 7] = ["Sid", "Effect", "Action", "NotAction", "Resource", "NotResource", "Condition"];

pub(super) const POLICY_FIELDS: [&str; 3] = ["ID", "Version", "Statement"];

pub(super) const BP_STATEMENT_FIELDS: [&str; 8] = ["Sid", "Effect", "Principal", "Action", "NotAction", "Resource", "NotResource", "Condition"];
