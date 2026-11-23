//! Network credential provider of the S3 client: IAM (EC2 instance role, ECS / container credentials and the
//! EKS web identity token exchanged at STS).
//!
//! `Provider::Retrieve` is synchronous, so HTTP is executed on a short lived helper thread with
//! its own runtime (safe to call from inside a tokio worker).

#![warn(unused_must_use)]

mod constants;
mod expiry;
mod http_resp;
mod helper_sts;
mod eks_identity;
mod iam_environment;
mod iam;

pub(crate) use expiry::Expiry;
pub(crate) use http_resp::HttpResp;
pub(crate) use helper_sts::{blocking_http, on_helper_thread};
pub use eks_identity::EKSIdentity;
pub(crate) use iam_environment::IamEnvironment;
pub use iam::IAM;

use constants::{DEFAULT_EXPIRY_WINDOW, STS_VERSION};
use helper_sts::{json_credentials, sts_error, sts_token_request};
