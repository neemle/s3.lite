use s3lite_types::reloc::api_errors::APIErrorCode;
use anyhow::Error;
use crate::cmd::lowered::cmd_api_errors_to_api_error_code::rule::Rule;

// The error being classified: the whole chain (`err`) and its deepest cause (`leaf`, Go's unwrapAll). Every check reads
// these two borrows and never a copy: `&Error -> Error` copies keep only registered types, so a typed error that was not
// registered (IamError, RequestError, a Shared reader failure, ...) turned into InternalError.
pub struct ErrorProbe<'a> {
    pub err: &'a Error,
    pub leaf: &'a (dyn std::error::Error + 'static),
}

impl<'a> ErrorProbe<'a> {
    pub fn new(err: &'a Error) -> Self {
        Self { err, leaf: err.root_cause() }
    }

    // Is the leaf the sentinel `expected`?
    pub fn has<Sentinel: std::error::Error + PartialEq + 'static>(&self, expected: &Sentinel) -> bool {
        s3lite_errkit::has(self.leaf, expected)
    }

    // Is the leaf, or an error it carries (the payload of an `io::Error`, a `Shared` failure), of type `Typed`?
    pub fn is_typed<Typed: std::error::Error + 'static>(&self) -> bool {
        s3lite_errkit::find::<_, Typed>(self.leaf).is_some()
    }

    pub fn first_code(&self, rules: &[Rule]) -> Option<APIErrorCode> {
        rules.iter().find(|rule| (rule.matches)(self)).map(|rule| rule.code)
    }
}
