use super::*;

fn statement(action: Action, scope: &str) -> BPStatement {
    BPStatement {
        effect: ALLOW,
        principal: new_principal("reader-*"),
        actions: new_action_set(action),
        resources: new_resource_set(new_resource(scope)),
        ..Default::default()
    }
}

fn request(action: Action, account: &str, object: &str) -> BucketPolicyArgs {
    BucketPolicyArgs {
        action,
        account_name: account.into(),
        bucket_name: "archive".into(),
        object_name: object.into(),
        ..Default::default()
    }
}

mod bucket_policy_tests;
mod bucket_statement_tests;
