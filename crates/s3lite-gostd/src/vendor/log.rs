//! vendor shim `log` (owner: G1) -- stand-in for Go stdlib `log` package (standard logger writing to stderr).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicI64, Ordering};

pub const Ldate: i64 = 1 << 0;
pub const Ltime: i64 = 1 << 1;
pub const Lmicroseconds: i64 = 1 << 2;
pub const Llongfile: i64 = 1 << 3;
pub const Lshortfile: i64 = 1 << 4;
pub const LUTC: i64 = 1 << 5;
pub const Lmsgprefix: i64 = 1 << 6;
pub const LstdFlags: i64 = Ldate | Ltime;

static flags: AtomicI64 = AtomicI64::new(LstdFlags);
static prefix: once_cell::sync::Lazy<parking_lot::RwLock<String>> =
    once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(String::new()));

/// SetFlags sets the output flags for the standard logger.
pub fn SetFlags(flag: i64) {
    flags.store(flag, Ordering::SeqCst);
}

/// Flags returns the output flags for the standard logger.
pub fn Flags() -> i64 {
    flags.load(Ordering::SeqCst)
}

/// SetPrefix sets the output prefix for the standard logger.
pub fn SetPrefix(p: &str) {
    *prefix.write() = p.to_string();
}

/// Prefix returns the output prefix for the standard logger.
pub fn Prefix() -> String {
    prefix.read().clone()
}

fn timestamp(f: i64) -> String {
    let fmt_t = if f & Lmicroseconds != 0 { "%H:%M:%S%.6f" } else { "%H:%M:%S" };
    let mut out = String::new();
    macro_rules! stamp {
        ($n:expr) => {{
            let n = $n;
            if f & Ldate != 0 {
                out.push_str(&n.format("%Y/%m/%d").to_string());
                out.push(' ');
            }
            if f & (Ltime | Lmicroseconds) != 0 {
                out.push_str(&n.format(fmt_t).to_string());
                out.push(' ');
            }
        }};
    }
    if f & LUTC != 0 {
        stamp!(crate::domain::kernel::gotime::Now());
    } else {
        stamp!(chrono::Local::now());
    }
    out
}

fn output(s: &str) {
    let f = Flags();
    let pfx = Prefix();
    let mut line = String::new();
    if f & Lmsgprefix == 0 {
        line.push_str(&pfx);
    }
    if f & (Ldate | Ltime | Lmicroseconds) != 0 {
        line.push_str(&timestamp(f));
    }
    if f & Lmsgprefix != 0 {
        line.push_str(&pfx);
    }
    line.push_str(s);
    if !line.ends_with('\n') {
        line.push('\n');
    }
    eprint!("{}", line);
}

/// Print calls Output to print to the standard logger.
pub fn Print<D: std::fmt::Display>(v: D) {
    output(&v.to_string());
}

/// Printf prints an already-formatted message (use format! / fmt::Sprintf at the call site).
pub fn Printf(s: &str) {
    output(s);
}

/// Println prints to the standard logger.
pub fn Println<D: std::fmt::Display>(v: D) {
    output(&v.to_string());
}

/// Fatal is equivalent to Print() followed by a call to os.Exit(1).
pub fn Fatal<D: std::fmt::Display>(v: D) -> ! {
    output(&v.to_string());
    std::process::exit(1)
}

/// Fatalf is equivalent to Printf() followed by a call to os.Exit(1). The message is already formatted.
pub fn Fatalf(s: &str) -> ! {
    output(s);
    std::process::exit(1)
}

/// Fatalln is equivalent to Println() followed by a call to os.Exit(1).
pub fn Fatalln<D: std::fmt::Display>(v: D) -> ! {
    output(&v.to_string());
    std::process::exit(1)
}

/// Panic is equivalent to Print() followed by a call to panic().
pub fn Panic<D: std::fmt::Display>(v: D) -> ! {
    let s = v.to_string();
    output(&s);
    panic!("{}", s)
}

/// Panicf is equivalent to Printf() followed by a call to panic(). The message is already formatted.
pub fn Panicf(s: &str) -> ! {
    output(s);
    panic!("{}", s)
}

/// Panicln is equivalent to Println() followed by a call to panic().
pub fn Panicln<D: std::fmt::Display>(v: D) -> ! {
    Panic(v)
}

/// Logger represents an active logging object (writes to stderr with its own prefix/flags).
#[derive(Clone, Debug)]
pub struct Logger {
    pub prefix: String,
    pub flags: i64,
}

/// New creates a new Logger (output always goes to stderr in this shim).
pub fn New(prefix_: &str, flag: i64) -> Logger {
    Logger { prefix: prefix_.to_string(), flags: flag }
}

/// Default returns the standard logger used by the package-level output functions.
pub fn Default() -> Logger {
    Logger { prefix: Prefix(), flags: Flags() }
}

impl Logger {
    pub fn SetPrefix(&mut self, p: &str) {
        self.prefix = p.to_string();
    }
    pub fn SetFlags(&mut self, f: i64) {
        self.flags = f;
    }
    pub fn Printf(&self, s: &str) {
        eprintln!("{}{}", self.prefix, s.trim_end_matches('\n'));
    }
    pub fn Println<D: std::fmt::Display>(&self, v: D) {
        eprintln!("{}{}", self.prefix, v);
    }
    pub fn Print<D: std::fmt::Display>(&self, v: D) {
        eprintln!("{}{}", self.prefix, v);
    }
    pub fn Fatalf(&self, s: &str) -> ! {
        self.Printf(s);
        std::process::exit(1)
    }
    pub fn Fatalln<D: std::fmt::Display>(&self, v: D) -> ! {
        self.Println(v);
        std::process::exit(1)
    }
}
