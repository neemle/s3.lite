//! Narrow ports of the six hubs of the server core (DOS-101..106). Each file holds the traits one group of consumers
//! needs from a hub (at most five methods per trait, named by what the consumer wants); the hub implements them all and
//! hands out one aggregate trait (`IamHub`, ...) which only exists so that the process state can keep one trait object
//! per hub and upcast it to the narrow trait a consumer asks for.
#![warn(unused_must_use)]

pub mod iam;
pub mod node;
pub mod runtime;
