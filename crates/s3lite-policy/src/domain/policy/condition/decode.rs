//! UnmarshalJSON of Value, ValueSet and Functions, following Go's decoder (value.go, valueset.go, func.go).
use super::*;

/// raw_bytes_text - fmt.Sprintf("%v", []byte): "[1 2 3]".
fn raw_bytes_text(raw: &[u8]) -> String {
    format!(
        "[{}]",
        raw.iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    )
}

/// unknown_data - the error of Value.UnmarshalJSON for a value that is no bool, int or string.
fn unknown_data(n: &Node, data: &[u8]) -> JsonErr {
    JsonErr::msg(format!("unknown json data '{}'", raw_bytes_text(n.raw(data))))
}

/// value_from_node - Value.UnmarshalJSON: tries bool (null is accepted as false), int and string.
pub(crate) fn value_from_node(n: &Node, data: &[u8]) -> std::result::Result<Value, JsonErr> {
    match &n.k {
        K::Bool(b) => Ok(Value::Bool(*b)),
        K::Null => Ok(Value::Bool(false)),
        K::Num(t) => t.parse::<i64>().map(Value::Int).map_err(|_| unknown_data(n, data)),
        K::Str(s) => Ok(Value::Str(s.clone())),
        _ => Err(unknown_data(n, data)),
    }
}

/// decode_values - json.Unmarshal(data, &[]Value): every element is decoded, the first error is reported.
fn decode_values(elems: &[Node], data: &[u8]) -> std::result::Result<Vec<Value>, JsonErr> {
    let mut first: Option<JsonErr> = None;
    let mut values = Vec::new();
    for e in elems {
        match value_from_node(e, data) {
            Ok(v) => values.push(v),
            Err(error) => {
                first.get_or_insert(error);
            }
        }
    }
    match first {
        Some(e) => Err(e),
        None => Ok(values),
    }
}

/// valueset_from_node - ValueSet.UnmarshalJSON: a single value or an array of values.
pub(crate) fn valueset_from_node(n: &Node, data: &[u8]) -> std::result::Result<ValueSet, JsonErr> {
    if let Ok(v) = value_from_node(n, data) {
        return Ok(new_value_set([v]));
    }
    let K::Arr(elems) = &n.k else {
        return Err(JsonErr::type_err(n.kind(), "[]condition.Value"));
    };
    let values = decode_values(elems, data)?;
    if values.is_empty() {
        return Err(JsonErr::msg("invalid value"));
    }
    let mut set = new_value_set(std::iter::empty());
    for v in values {
        if set.0.contains(&v) {
            return Err(JsonErr::msg(format!("duplicate value found '{}'", v)));
        }
        set.add_entry(v);
    }
    Ok(set)
}

/// Nm - map[string]map[string]ValueSet in document order (Go iterates such a map in an order that is, most often,
/// the order the entries were inserted in); a repeated key replaces the earlier value in place.
type Nm = Vec<(String, Vec<(String, ValueSet)>)>;

fn put<T>(list: &mut Vec<(String, T)>, key: &str, value: T) {
    match list.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => list.push((key.to_string(), value)),
    }
}

/// decode_inner - a map[string]ValueSet member.
fn decode_inner(dec: &mut Dec, n: &Node, data: &[u8]) -> Vec<(String, ValueSet)> {
    let mut out = Vec::new();
    match &n.k {
        K::Null => {}
        K::Obj(entries) => {
            for (k, v) in entries {
                dec.push(k);
                match valueset_from_node(v, data) {
                    Ok(set) => put(&mut out, k, set),
                    Err(e) => dec.fail(e),
                }
                dec.pop();
            }
        }
        _ => dec.type_err(n.kind(), "map[string]condition.ValueSet"),
    }
    out
}

/// decode_nm - json.Unmarshal(data, &nm) into map[string]map[string]ValueSet.
fn decode_nm(dec: &mut Dec, n: &Node, data: &[u8]) -> Nm {
    let mut nm: Nm = Vec::new();
    match &n.k {
        K::Null => {}
        K::Obj(entries) => {
            for (k, v) in entries {
                dec.push(k);
                let inner = decode_inner(dec, v, data);
                dec.pop();
                put(&mut nm, k, inner);
            }
        }
        _ => dec.type_err(n.kind(), "map[string]map[string]condition.ValueSet"),
    }
    nm
}

fn build_functions(nm: Nm) -> std::result::Result<Functions, JsonErr> {
    let mut funcs = Vec::new();
    for (name_string, args) in nm {
        let n = parse_name(&name_string).map_err(JsonErr::msg)?;
        for (key_string, values) in args {
            let key = parse_key(&key_string).map_err(JsonErr::msg)?;
            funcs.push(new_function(&n, key, &values).map_err(JsonErr::msg)?);
        }
    }
    Ok(Functions(funcs))
}

/// functions_from_node - Functions.UnmarshalJSON.
pub(crate) fn functions_from_node(n: &Node, data: &[u8]) -> std::result::Result<Functions, JsonErr> {
    let mut dec = Dec::new("", false);
    let nm = decode_nm(&mut dec, n, data);
    let nm = dec.finish(nm)?;
    if nm.is_empty() {
        return Err(JsonErr::msg("condition must not be empty"));
    }
    build_functions(nm)
}
