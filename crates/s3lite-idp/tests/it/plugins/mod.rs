//! The AuthN plugin (`identity::plugin`), the AuthZ plugin and the OPA connector (`policy::{plugin,opa}`) against a
//! fake endpoint, plus the STS TLS identity settings.

mod close_fn;
mod authn_lookup;
mod lookup_opa;
mod authn;

use close_fn::{CloseFn};
use authn_lookup::{counter, pol_args};
use authn::{Authn};
