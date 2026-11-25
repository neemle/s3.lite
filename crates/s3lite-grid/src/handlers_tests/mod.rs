//! Typed handlers, remote errors, handler ids, subroutes and manager registration over a two node grid.

pub(crate) mod text;
pub(crate) mod unwritable;
pub(crate) mod subroute_assert;
pub(crate) mod assert_remote;
pub(crate) mod registration_cannot;
pub(crate) mod named_rounds_serve;
pub(crate) mod rounds_serve;
pub(crate) mod recycle_switch;

pub(crate) mod flaky_payload;
