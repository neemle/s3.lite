//! Every request of the S3 surface run once for each method of the object layer, with every call of that method failing (and with
//! the second call of it failing): the sweeps of `bucket_failing` and `failing_storage` fail the one call of a given number, which
//! leaves out the calls whose context carries no request (the stores of the bucket metadata, the work after the answer). Whatever
//! fails, the reply is a whole S3 reply.
use crate::tests::faults::bucket_failing::{prepare, site, site_with};
use crate::tests::faults::constants::{
    CORS, ENCRYPTION, HOLD, LIFECYCLE, LOCK, NOTIFICATION, PARTS, RETENTION, TAGS, UPLOADS, VERSIONING_ON,
};
use crate::tests::faults::site::Site;
use crate::tests::faults::start::Start;
use crate::tests::{Gateway, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;

mod method_cases;
mod method_runs;
pub(crate) use method_cases::*;
pub(crate) use method_runs::*;
