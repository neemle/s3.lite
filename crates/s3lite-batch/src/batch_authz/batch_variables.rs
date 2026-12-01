use std::collections::HashMap;
use crate::pkg::policy;
use crate::pkg::policy::condition;
use crate::batch_authz::batch_job::batch_condition_value_needs_variables;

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
#[cfg(test)]
#[path = "batch_variables_tests.rs"]
mod batch_variables_tests;
