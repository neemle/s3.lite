use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::value::ValueSet;
use crate::domain::policy::condition::func::Function;

pub(super) type Ctor = fn(Key, &ValueSet, &str) -> std::result::Result<Function, String>;
