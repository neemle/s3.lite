use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::name::Name;
use crate::domain::policy::condition::value::ValueSet;
use crate::domain::policy::wire_json::marshal_string;
use std::collections::BTreeMap;
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::func::Functions;
use crate::domain::policy::condition::func::IntoFunctionList;
use crate::domain::policy::condition::func::constants::CONDITION_FUNC_MAP;

/// NewFunctions - returns new Functions with given function list.
pub fn new_functions<T: IntoFunctionList>(functions: T) -> Functions {
    Functions(functions.into_function_list())
}

pub(super) fn marshal_keys(keys: &BTreeMap<String, ValueSet>, out: &mut String) -> std::result::Result<(), String> {
    out.push('{');
    for (i, (k, value)) in keys.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        marshal_string(k, out);
        out.push(':');
        value.marshal(out)?;
    }
    out.push('}');
    Ok(())
}

/// newFunction - conditionFuncMap[name](key, values, qualifier).
pub(crate) fn new_function(n: &Name, key: Key, values: &ValueSet) -> std::result::Result<Function, String> {
    match CONDITION_FUNC_MAP.iter().find(|(name, _)| *name == n.name) {
        Some((_, ctor)) => ctor(key, values, &n.qualifier),
        None => Err(format!("condition {} is not handled", n)),
    }
}
