use crate::cmd::object_api_errors::object_err_builder::ObjectErrBuilder;

// ObjectErrRule - the storage error texts that toObjectErr maps to one object layer error.
pub(super) struct ObjectErrRule {
    pub(super) texts: Vec<String>,
    pub(super) build: ObjectErrBuilder,
}
