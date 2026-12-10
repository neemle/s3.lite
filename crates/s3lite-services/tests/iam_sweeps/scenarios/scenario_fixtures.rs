use super::*;

pub(super) const ROOT_SECRET_KEY: &str = "rootsecretkey1234";
pub(super) const READ_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::data","arn:aws:s3:::data/*"]}]}"#;
pub(super) const WRITE_DATA_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::data/*"]}]}"#;

pub(super) fn ctx() -> Ctx {
    Ctx::background()
}

pub(super) fn policy_of(document: &str) -> policy::Policy {
    policy::parse_config(std::io::Cursor::new(document.as_bytes().to_vec())).expect("policy document")
}

pub(super) fn user_request(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: secret_key.to_string(), policy: String::new(), status: ACCOUNT_ENABLED }
}

pub(super) fn get_object(account: &str, bucket: &str, object: &str) -> policy::Args {
    let action = policy::Action::from(policy::GET_OBJECT_ACTION);
    policy::Args { account_name: account.to_string(), action: action.clone(), original_action: action, bucket_name: bucket.to_string(), object_name: object.to_string(), ..Default::default() }
}

/// A temporary credential of `parent` valid for an hour, signed with the secret key of the root user.
pub fn temporary_credentials(parent: &str, extra: &[(&str, serde_json::Value)]) -> auth::Credentials {
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix()));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    for (name, value) in extra {
        claims.insert(name.to_string(), value.clone());
    }
    let mut credentials = auth::get_new_credentials_with_metadata(&mut claims, ROOT_SECRET_KEY).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}

pub(super) fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

pub(super) fn key(name: &str, user_type: IAMUserType, is_group: bool) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type, is_group }
}
