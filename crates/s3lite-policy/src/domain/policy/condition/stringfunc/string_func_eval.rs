use base64::Engine as _;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::name::{
    FOR_ALL_VALUES, Name,
};
use crate::domain::policy::condition::value::{
    ValueSet, get_values_by_key, new_string_value, new_value_set,
};
use crate::domain::policy::wire_json::wire_quote;
use crate::domain::policy::types::wire_to_lower;
use s3lite_kernel::domain::kernel::wildcard;
use std::collections::HashMap;
use crate::domain::kernel::set::StringSet;
use crate::domain::policy::condition::stringfunc::string_func::{like_decision, substitute};

/// StringFunc - the string conditions share this representation; `like` selects the wildcard evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct StringFunc {
    pub n: Name,
    pub k: Key,
    pub values: StringSet,
    pub ignore_case: bool,
    pub base64: bool,
    pub negate: bool,
    pub like: bool,
}

impl StringFunc {
fn eval_set(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let mut rvalues = StringSet(get_values_by_key(values, &self.k).into_iter().collect());
        let mut fvalues = self.values.apply_func(|value| substitute(value, values));
        if self.ignore_case {
            rvalues = rvalues.apply_func(wire_to_lower);
            fvalues = fvalues.apply_func(wire_to_lower);
        }
        let ivalues = rvalues.intersection(&fvalues);
        if self.n.qualifier == FOR_ALL_VALUES {
            return rvalues.is_blank() || rvalues.equals(&ivalues);
        }
        !ivalues.is_blank()
    }

fn eval_like(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        let fvalues = self.values.apply_func(|value| substitute(value, values));
        let all = self.n.qualifier == FOR_ALL_VALUES;
        for value in rvalues.iter() {
            let matched = !fvalues.func_match(wildcard::match_, value).is_blank();
            if let Some(result) = like_decision(all, matched) {
                return result;
            }
        }
        all
    }

/// evaluate - evaluates this condition function with given values.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let result = if self.like { self.eval_like(values) } else { self.eval_set(values) };
        if self.negate {
            return !result;
        }
        result
    }

/// String - string representation (equality and statement hashing use it).
    pub fn string(&self) -> String {
        let quoted: Vec<String> = self.values.0.iter().map(|value| wire_quote(value)).collect();
        format!("{}:{}:[{}]", self.n, self.k, quoted.join(" "))
    }

/// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut value_map = HashMap::new();
        if !self.k.is_valid() {
            return value_map;
        }
        let mut values = new_value_set(std::iter::empty());
        for value in self.values.0.iter() {
            if self.base64 {
                values.add_entry(new_string_value(&base64::engine::general_purpose::STANDARD.encode(value.as_bytes())));
            } else {
                values.add_entry(new_string_value(value));
            }
        }
        value_map.insert(self.k.clone(), values);
        value_map
    }
}
