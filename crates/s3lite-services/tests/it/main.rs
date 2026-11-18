//! Behaviour tests of the services that need real drives: one test binary, with a server fixture ([`support::TestServer`]:
//! pools of temporary drives under the real object layer and the service shells of the boot) and a single erasure set whose
//! drives can fail ([`drive_set::DriveSet`]).
mod drive_set;
mod faulty_drive;
mod config;
mod console_logger;
mod healing;
mod multipart;
mod support;
mod scanner;
