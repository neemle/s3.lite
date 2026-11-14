//! vendor shim `pb` (owner: G4) -- stand-in for github.com/cheggaaa/pb (only GetTerminalWidth is used).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

#[cfg(unix)]
fn terminalWidth() -> Option<i32> {
    // TIOCGWINSZ on stdout, then stderr, then stdin.
    for fd in [libc::STDOUT_FILENO, libc::STDERR_FILENO, libc::STDIN_FILENO] {
        unsafe {
            let mut ws: libc::winsize = std::mem::zeroed();
            if libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 {
                return Some(ws.ws_col as i32);
            }
        }
    }
    None
}

#[cfg(windows)]
fn terminalWidth() -> Option<i32> {
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct ConsoleScreenBufferInfo {
        dwSize: Coord,
        dwCursorPosition: Coord,
        wAttributes: u16,
        srWindow: SmallRect,
        dwMaximumWindowSize: Coord,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(nStdHandle: u32) -> isize;
        fn GetConsoleScreenBufferInfo(hConsoleOutput: isize, info: *mut ConsoleScreenBufferInfo) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    for h in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe {
            let handle = GetStdHandle(h);
            let mut info = ConsoleScreenBufferInfo::default();
            if handle != 0 && handle != -1 && GetConsoleScreenBufferInfo(handle, &mut info) != 0 {
                let w = (info.srWindow.right - info.srWindow.left + 1) as i32;
                if w > 0 {
                    return Some(w);
                }
            }
        }
    }
    None
}

#[cfg(not(any(unix, windows)))]
fn terminalWidth() -> Option<i32> {
    None
}

/// GetTerminalWidth returns the width of the terminal in columns.
pub fn GetTerminalWidth() -> Result<i32> {
    if let Some(w) = terminalWidth() {
        return Ok(w);
    }
    if let Ok(c) = std::env::var("COLUMNS") {
        if let Ok(w) = c.trim().parse::<i32>() {
            if w > 0 {
                return Ok(w);
            }
        }
    }
    Err(anyhow!("unable to determine terminal width"))
}
