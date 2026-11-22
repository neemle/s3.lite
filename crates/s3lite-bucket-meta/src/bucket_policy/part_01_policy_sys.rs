use s3lite_service_core::cmd::BucketMetaSlot;
use std::collections::HashMap;
use s3lite_service_core::cmd::PolicySys;
use std::sync::LazyLock;
use s3lite_urlkit as url;
use s3lite_auth::auth;
use s3lite_service_core::internal::http as xhttp;
use s3lite_service_core::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_policy::domain::policy::condition;

 // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
















// NewPolicySys - creates new policy system.
pub fn new_policy_sys_over(metadata: BucketMetaSlot) -> PolicySys {
    PolicySys { meta: metadata }
}

pub fn get_sts_condition_values(form: &url::Values, _lc: &str, _cred: &auth::Credentials) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    let d = form.get_value("DurationSeconds");
    if !d.is_empty() {
        m.insert("DurationSeconds".to_string(), vec![d]);
    }
    m
}









