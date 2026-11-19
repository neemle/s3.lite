//! Object Lock when the clock the retention dates are compared with cannot be read (the NTP server of the deployment does
//! not answer): nothing can be proven to have expired, so every check keeps the lock. The clock is chosen once per process,
//! which is why these tests have a binary of their own.
mod prelude;

mod unreadable_clock;
