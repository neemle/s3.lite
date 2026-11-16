//! Adapters of the composition root: the implementations of the library crates' ports (hooks, environments, backends)
//! over the process-wide state of `s3lite-services`. The crates define the ports (`ConsoleEnv`, `GatewayEnv`,
//! `ConsoleBackend`, `IamBackend`, `ServerApi`); they never see these types, the composition root (`cmd::server_main`) builds them and passes them to the constructors.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod console_backend;
pub mod console_env;
pub mod console_iam;
pub mod gateway_env;
