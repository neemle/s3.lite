//! Small helpers every IAM test uses.
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, ACCOUNT_ENABLED, AddOrUpdateUserReq};
use s3lite_services::pkg::policy;

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// The request that creates an enabled user with the secret key.
pub fn user_request(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: secret_key.to_string(), policy: String::new(), status: ACCOUNT_ENABLED }
}

/// The request that creates a disabled user.
pub fn disabled_user_request(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { status: ACCOUNT_DISABLED, ..user_request(secret_key) }
}

pub const READ_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::data","arn:aws:s3:::data/*"]}]}"#;
pub const WRITE_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::data/*"]}]}"#;
pub const DENY_SECRET_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:*"],"Resource":["arn:aws:s3:::data/secret/*"]}]}"#;

pub fn policy_of(document: &str) -> policy::Policy {
    policy::parse_config(std::io::Cursor::new(document.as_bytes().to_vec())).expect("policy document")
}

/// The arguments of an S3 request of `account` on `bucket`/`object`.
pub fn s3_request(account: &str, action: policy::Action, bucket: &str, object: &str) -> policy::Args {
    policy::Args { account_name: account.to_string(), action: action.clone(), original_action: action, bucket_name: bucket.to_string(), object_name: object.to_string(), ..Default::default() }
}

pub fn get_object(account: &str, bucket: &str, object: &str) -> policy::Args {
    s3_request(account, policy::Action::from(policy::GET_OBJECT_ACTION), bucket, object)
}

pub fn put_object(account: &str, bucket: &str, object: &str) -> policy::Args {
    s3_request(account, policy::Action::from(policy::PUT_OBJECT_ACTION), bucket, object)
}

/// The text of an error, with its causes.
pub fn text<T>(result: anyhow::Result<T>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => format!("{error:#}"),
    }
}
