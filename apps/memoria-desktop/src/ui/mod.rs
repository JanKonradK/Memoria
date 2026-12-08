//! The RSX views. `app` is the main window's root and owns the shell; `snip`
//! is the overlay window's root, which reports back over a channel.

pub mod app;
pub mod chrome;
pub mod shell_strip;
pub mod snip;
pub mod today_steps;

/// Wall-clock milliseconds, the unit every deadline is in.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
