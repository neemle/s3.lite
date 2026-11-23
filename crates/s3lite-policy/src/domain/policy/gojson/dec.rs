use std::fmt::Write as _;
use crate::domain::policy::gojson::format_marshaler::pointer_token;
use crate::domain::policy::gojson::json_err::JsonErr;

/// Dec - the state of one Go decoder run: the root type name, the path of the value being decoded, the first
/// (non-fatal) error and DisallowUnknownFields. Decoding continues after an error; the first one is reported.
pub struct Dec {
    pub disallow: bool,
    root: &'static str,
    path: Vec<String>,
    first: Option<JsonErr>,
}

impl Dec {
pub fn new(root: &'static str, disallow: bool) -> Dec {
        Dec { disallow, root, path: Vec::new(), first: None }
    }

/// push - descends into an object member (its name as it appears in the input) or an array element.
    pub fn push(&mut self, token: &str) {
        self.path.push(pointer_token(token));
    }

pub fn pop(&mut self) {
        self.path.pop();
    }

/// fail - records an error unless one has been recorded already.
    pub fn fail(&mut self, json_error: JsonErr) {
        if self.first.is_none() {
            self.first = Some(json_error);
        }
    }

/// type_err - records an UnmarshalTypeError for the value at the current path.
    pub fn type_err(&mut self, value: &str, ty: &str) {
        let (state, field) = if self.path.is_empty() { (String::new(), String::new()) } else { (self.root.to_string(), self.path.join(".")) };
        self.fail(JsonErr::Type { value: value.to_string(), ty: ty.to_string(), st: state, field });
    }

/// finish - the result of Unmarshal: the first recorded error, or the value.
    pub fn finish<T>(self, value: T) -> Result<T, JsonErr> {
        match self.first {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }
}
