//! An object layer that does what the real one does until a call is told to fail: the operations are driven through it to take
//! the error branch behind every call they make to the storage. `fail("put_object")` makes every call of that method fail,
//! `fail_after("put_object", 1)` lets one call pass first, and `sweep` runs a request once for each storage call it makes
//! with that one call failing.

mod faulty_objects;
mod faulty_objects_fail_install;

pub(crate) use faulty_objects::FaultyObjects;
