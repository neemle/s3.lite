
// ---------------------------------------------------------------------------------------------
// decode errors
// ---------------------------------------------------------------------------------------------

/// JsonErr - an error of a reference decode: an UnmarshalTypeError (with the root type name and the path of the
/// value) or any other message (custom unmarshaler errors, unknown fields).
#[derive(Clone, Debug)]
pub enum JsonErr {
    Type { value: String, ty: String, st: String, field: String },
    Msg(String),
}

impl JsonErr {
pub fn msg(message: impl Into<String>) -> JsonErr {
        JsonErr::Msg(message.into())
    }

/// type_err - UnmarshalTypeError{Value: kind, Type: ty} with no path (a value of the root).
    pub fn type_err(value: &str, ty: &str) -> JsonErr {
        JsonErr::Type { value: value.to_string(), ty: ty.to_string(), st: String::new(), field: String::new() }
    }

/// text - UnmarshalTypeError.Error() of the json/v2 based encoding/json.
    pub fn text(&self) -> String {
        match self {
            JsonErr::Msg(message) => message.clone(),
            JsonErr::Type { value, ty, st, field } => {
                if st.is_empty() && field.is_empty() {
                    return format!("json: cannot unmarshal {} into Go value of type {}", value, ty);
                }
                // as a heuristic, a path ending in an array index does not say "the reference
                // struct field"
                let last = field.rsplit_once('.').map_or(field.as_str(), |(_, last)| last);
                let into = if last.bytes().all(|byte| byte.is_ascii_digit()) { "" } else { "Go struct field " };
                format!("json: cannot unmarshal {} into {}{}.{} of type {}", value, into, st, field, ty)
            }
        }
    }
}
