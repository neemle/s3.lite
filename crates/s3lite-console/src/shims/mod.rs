//! The Go `console` package family as the root crate names it (`vendor::console`, `console_api`, `consoleapi`,
//! `console_operations`, `consolecerts`, `consoleoauth2`): typed globals, the swagger registry stand-in and the
//! `Server` that starts the console adapter. The root `vendor::*` modules re-export these one for one.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod console;
pub mod console_api;
pub mod console_operations;
pub mod consoleapi;
pub mod consolecerts;
pub mod consoleoauth2;
