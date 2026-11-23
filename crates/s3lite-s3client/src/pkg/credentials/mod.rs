//! s3client/pkg/credentials -- the static provider and the network providers the server uses (IAM: EC2 / ECS / EKS web identity).
#![warn(unused_must_use)]
mod credentials;
pub(crate) mod providers;
pub use credentials::*;
pub use providers::*;
