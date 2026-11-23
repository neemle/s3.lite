//! An object layer that does what the real one does until it is told that a call fails: the handlers of the admin API are
//! driven through it (`install`) to reach the error branches of the calls that go to the storage. `fail("put_object")` makes
//! every call of that method fail, `fail_after("put_object", 1)` lets one call pass first.

mod faulty_objects;
mod faulty_objects_fail_sweep;
mod refused_lock;

pub(crate) use faulty_objects::FaultyObjects;

use refused_lock::{RefusedLock};
