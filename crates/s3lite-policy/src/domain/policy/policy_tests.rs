use super::Decision::{AllowDecision, DenyDecision, NoDecision};
use super::*;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};

fn request(action: Action, bucket: &str, object: &str) -> Args {
    Args {
        action,
        bucket_name: bucket.into(),
        object_name: object.into(),
        ..Default::default()
    }
}

fn allow(action: Action, scope: &str) -> Statement {
    Statement {
        effect: ALLOW,
        actions: new_action_set(action),
        resources: new_resource_set(new_resource(scope)),
        ..Default::default()
    }
}

mod grants_action_tests;
mod policy_first_tests;
mod statement_permissions_tests;
