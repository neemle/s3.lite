//! The STS API (`POST /` on the S3 endpoint) as native handlers: the surface claims the requests of its six flavours (and no
//! others), every flavour answers in the AWS XML error format (missing parameters, bad actions, a server whose IAM is not
//! ready), the form of a request is read once from the query and the body, and the pure parts behind the handlers (error
//! codes, the parent user of an OpenID login, expiries, the source of an LDAP login) are right.

mod constants;
mod iam_form;
mod code_an;
mod reply;

use constants::{FORM, SIGNED};
use iam_form::{fresh_iam, head};
use reply::{Reply};
