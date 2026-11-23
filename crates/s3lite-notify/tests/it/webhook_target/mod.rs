//! The webhook target against an in-process HTTP server: request shape, authorization header forms, status handling,
//! offline detection, address defaults and the persistent queue (save while offline, replay, send from store).

mod target_an;
mod target_https;
mod constants;

