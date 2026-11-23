//! Runtime ports (DOS-106): the clock, the randomness and the configuration snapshot a service is handed instead of reading
//! the process state. Time and randomness behind ports make the services deterministic in tests; a `ConfigView` is the
//! snapshot of a configuration that is replaced as a whole when it is reloaded.

#![warn(unused_must_use)]

mod clock;
mod system_clock;
mod rng;
mod manual_clock;
mod seeded_rng;
mod config_view;
mod config_publisher;
mod setting_cell;
mod setting_read;
mod setting_write;
#[cfg(test)]
mod runtime_clock_tests;

pub use clock::Clock;
pub use system_clock::SystemClock;
pub use rng::Rng;
pub use manual_clock::ManualClock;
pub use seeded_rng::SeededRng;
pub use config_view::ConfigView;
pub use config_publisher::ConfigPublisher;
pub use setting_cell::SettingCell;
pub use setting_read::SettingRead;
pub use setting_write::SettingWrite;
