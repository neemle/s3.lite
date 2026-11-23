use crate::batch_authz::part_01_batch_job_submitter::{BatchAuthzRequest, BatchJobAuthzError};
use crate::batch_authz::part_02_batch_server_condition_keys::batch_key_supplied;
use crate::batch_handlers::BatchJobRequest;
use crate::batch_progress::batch_canonical_prefixes;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::BucketMetadataRegistry;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use std::sync::LazyLock;
use crate::pkg::policy;
use crate::pkg::policy::condition;

// batchStatementNeedsRequest reports whether a statement may apply to args
// and depends on request context that the job does not supply: a condition
// key, or a policy variable in a resource or a condition value. Applying
// such a statement without its value could grant (Allow) or drop (Deny)
// what a request with that context would not (see batchContextFree).
//
// Resources are matched first and without conditions; a statement is taken
// to apply whenever it might. A statement whose resources rule args out
// does not apply, whatever its conditions need. One whose resources hold a
// variable the job does not supply might match, so it may apply.
pub fn batch_statement_needs_request(statement: &policy::Statement, args: &policy::Args, supplied: &HashMap<String, bool>) -> bool {
    if (!statement.actions.match_(args.action) && !statement.actions.is_blank()) || statement.not_actions.match_(args.action) {
        return false;
    }
    let resource_variable = [&statement.resources, &statement.not_resources]
        .into_iter()
        .flat_map(|resources| resources.iter())
        .any(|resource| batch_unsupplied_variable(&resource.pattern, supplied));
    if resource_variable {
        return true;
    }
    if !batch_statement_may_apply(statement, args) {
        return false;
    }
    if statement.conditions.key_list().iter().any(|key| !batch_key_supplied(supplied, &key.string())) {
        return true;
    }
    // Policy variables in condition values.
    !statement.conditions.is_empty() && serde_json::to_vec(&statement.conditions).map_or(true, |data| batch_conditions_need_variables(&data, supplied))
}

// batchUnsuppliedVariable follows Resource.Match: only CommonKeys are expanded,
// and an unsupported ${...} sequence (including its nested text) stays literal.
pub fn batch_unsupplied_variable(text: &str, supplied: &HashMap<String, bool>) -> bool {
    let mut text = text;
    loop {
        let Some(start) = text.find("${") else { return false };
        text = &text[start + 2..];
        let Some(end) = text.find('}') else { return false };
        if condition::COMMON_KEYS_MAP.get(&condition::KeyName::from(&text[..end])).copied().unwrap_or(false) && !batch_key_supplied(supplied, &text[..end]) {
            return true;
        }
        text = &text[end + 1..];
    }
}

// Does a value of a condition (BinaryEquals decoded as the policy evaluator does before substitution) hold a variable
// that the job does not supply?
fn batch_condition_value_needs_variables(operator: &str, value: &condition::Value, supplied: &HashMap<String, bool>) -> bool {
    let Ok(mut text) = value.get_string() else { return true };
    if operator == "BinaryEquals" {
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&text) else { return true };
        text = String::from_utf8_lossy(&decoded).to_string();
    }
    condition::COMMON_KEYS.iter().any(|key| text.contains(&key.var_name()) && !batch_key_supplied(supplied, &key.to_string()))
}

// Conditions replace each recognized variable wherever it occurs in a string
// value, unlike the resource parser. Inspect values only, not condition keys,
// and decode BinaryEquals as the policy evaluator does before substitution.
pub fn batch_conditions_need_variables(data: &[u8], supplied: &HashMap<String, bool>) -> bool {
    let Ok(conditions) = serde_json::from_slice::<HashMap<String, HashMap<String, condition::ValueSet>>>(data) else {
        return true;
    };
    conditions.iter().any(|(operator, keys)| batch_operator_needs_variables(operator, keys, supplied))
}

// Does a condition operator with its keys hold a string value with a variable that the job does not supply?
fn batch_operator_needs_variables(operator: &str, keys: &HashMap<String, condition::ValueSet>, supplied: &HashMap<String, bool>) -> bool {
    let operator = operator.strip_prefix("ForAnyValue:").unwrap_or(operator);
    let operator = operator.strip_prefix("ForAllValues:").unwrap_or(operator);
    let operator = operator.strip_suffix("IfExists").unwrap_or(operator);
    let compares_strings = matches!(operator, "StringEquals" | "StringNotEquals" | "StringEqualsIgnoreCase" | "StringNotEqualsIgnoreCase" | "StringLike" | "StringNotLike" | "BinaryEquals");
    compares_strings && keys.values().flat_map(|values| values.iter()).any(|value| batch_condition_value_needs_variables(operator, value, supplied))
}

// batchStatementMayApply matches the resources of a statement, in both forms
// a bucket request can take. A statement whose resources the evaluator
// translates (S3 Tables and vectors actions cover S3 data actions) is taken
// to apply.
pub fn batch_statement_may_apply(statement: &policy::Statement, args: &policy::Args) -> bool {
    let translated_action = [&statement.actions, &statement.not_actions]
        .into_iter()
        .flat_map(|actions| actions.iter())
        .any(|action| policy::TableAction(action.clone()).is_valid() || policy::VectorsAction(action.clone()).is_valid());
    if translated_action {
        return true;
    }
    let other_resource_type = [&statement.resources, &statement.not_resources]
        .into_iter()
        .flat_map(|resources| resources.iter())
        .any(|resource| resource.type_ != policy::RESOURCE_ARNS3 && resource.type_ != policy::RESOURCE_ARN_ALL);
    if other_resource_type {
        return true;
    }
    let targets: Vec<String> = if args.object_name.is_empty() {
        vec![args.bucket_name.clone(), args.bucket_name.clone() + "/"]
    } else {
        vec![args.bucket_name.clone() + "/" + args.object_name.trim_start_matches('/')]
    };
    targets.iter().any(|target| {
        (statement.resources.is_empty() || statement.resources.match_(target, &args.condition_values))
            && (statement.not_resources.is_empty() || !statement.not_resources.match_(target, &args.condition_values))
    })
}

impl BatchJobRequest {
    // startAuthzRequests are the bucket actions a job needs before it acts on any
    // object: the listings it walks. Object actions are authorized per object.
    pub fn start_authz_requests(&self) -> Vec<BatchAuthzRequest> {
        let list = |bucket: &str, prefixes: Vec<String>| -> Vec<BatchAuthzRequest> {
            let mut prefixes = prefixes;
            if prefixes.is_empty() {
                prefixes = vec![String::new()];
            }
            let mut reqs: Vec<BatchAuthzRequest> = Vec::new();
            for prefix in prefixes.iter() {
                let mut values: HashMap<String, Vec<String>> = HashMap::new();
                values.insert(condition::S3_PREFIX.name(), vec![prefix.clone()]);
                reqs.push(BatchAuthzRequest { action: policy::LIST_BUCKET_ACTION, bucket: bucket.to_string(), values: values.clone(), ..Default::default() });
                reqs.push(BatchAuthzRequest { action: policy::LIST_BUCKET_VERSIONS_ACTION, bucket: bucket.to_string(), values: values.clone(), ..Default::default() });
            }
            reqs
        };
        // The same order as Type() and the job pool.
        if let Some(replicate) = self.replicate.as_ref() {
            if !replicate.remote_to_local() {
                return list(&replicate.source.bucket, replicate.source.prefix.prefixes());
            }
        } else if let Some(key_rotate) = self.key_rotate.as_ref() {
            return list(&key_rotate.bucket, vec![key_rotate.prefix.clone()]);
        } else if let Some(expire) = self.expire.as_ref() {
            return list(&expire.bucket, batch_canonical_prefixes(&expire.prefix.prefixes()));
        }
        Vec::new()
    }

    // jobSections counts the job types a definition holds. A job is one of them.
    pub fn job_sections(&self) -> i64 {
        [self.replicate.is_some(), self.key_rotate.is_some(), self.expire.is_some()].into_iter().filter(|defined| *defined).count() as i64
    }
}

pub static ERR_BATCH_JOB_SECTIONS: LazyLock<BatchJobAuthzError> = LazyLock::new(|| BatchJobAuthzError { reason: "a batch job must define exactly one job type".to_string() });
