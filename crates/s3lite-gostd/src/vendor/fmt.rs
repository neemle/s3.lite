//! vendor shim `fmt` (owner: G1) -- stand-in for the Go package/library of that name.
//! Re-exports the std::fmt items callers use as `fmt::Display` / `fmt::Formatter` / `fmt::Result`, and adds
//! best-effort Go printf-style helpers (Sprintf/Sprint/Sprintln/Errorf) over `&[&dyn Display]` args.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

pub use std::fmt::{
    format, Alignment, Arguments, Binary, Debug, Display, Error, Formatter, LowerExp, LowerHex, Octal, Pointer, Result,
    UpperExp, UpperHex, Write,
};

/// Stringer is implemented by any value that has a String method (Go fmt.Stringer).
pub trait Stringer {
    fn String(&self) -> String;
}

impl<T: std::fmt::Display> Stringer for T {
    fn String(&self) -> String {
        self.to_string()
    }
}

fn pad(s: String, width: Option<usize>, left: bool, zero: bool) -> String {
    let w = match width {
        Some(w) => w,
        None => return s,
    };
    let len = s.chars().count();
    if len >= w {
        return s;
    }
    let fill = w - len;
    if left {
        format!("{}{}", s, " ".repeat(fill))
    } else if zero {
        // keep a leading sign in front of the zeros
        if s.starts_with('-') || s.starts_with('+') {
            format!("{}{}{}", &s[..1], "0".repeat(fill), &s[1..])
        } else {
            format!("{}{}", "0".repeat(fill), s)
        }
    } else {
        format!("{}{}", " ".repeat(fill), s)
    }
}

fn go_exp(v: f64, prec: usize, upper: bool) -> String {
    // Rust: 1.234560e6 -> Go: 1.234560e+06
    let r = format!("{:.*e}", prec, v);
    let (mant, exp) = match r.split_once('e') {
        Some(x) => x,
        None => return r,
    };
    let e: i32 = exp.parse().unwrap_or(0);
    let out = format!("{}e{}{:02}", mant, if e < 0 { '-' } else { '+' }, e.abs());
    if upper {
        out.to_uppercase()
    } else {
        out
    }
}

/// Sprintf formats according to a (Go) format specifier and returns the resulting string.
/// Verbs consume args in order; because args are `Display` only, numeric verbs (%d %x %o %b %c %f %e %g)
/// re-parse the Display text of the arg.
pub fn Sprintf(format: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let chars: Vec<char> = format.chars().collect();
    let mut i = 0usize;
    let mut ai = 0usize;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '%' {
            out.push(c);
            continue;
        }
        // flags
        let (mut minus, mut plus, mut sharp, mut space, mut zero) = (false, false, false, false, false);
        while i < chars.len() {
            match chars[i] {
                '-' => minus = true,
                '+' => plus = true,
                '#' => sharp = true,
                ' ' => space = true,
                '0' => zero = true,
                _ => break,
            }
            i += 1;
        }
        // width
        let mut width: Option<usize> = None;
        if i < chars.len() && chars[i] == '*' {
            i += 1;
            if ai < args.len() {
                width = args[ai].to_string().parse::<i64>().ok().map(|w| {
                    if w < 0 {
                        minus = true;
                    }
                    w.unsigned_abs() as usize
                });
                ai += 1;
            }
        } else {
            let mut w = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                w.push(chars[i]);
                i += 1;
            }
            if !w.is_empty() {
                width = w.parse().ok();
            }
        }
        // precision
        let mut prec: Option<usize> = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            if i < chars.len() && chars[i] == '*' {
                i += 1;
                if ai < args.len() {
                    prec = args[ai].to_string().parse().ok();
                    ai += 1;
                }
            } else {
                let mut p = String::new();
                while i < chars.len() && chars[i].is_ascii_digit() {
                    p.push(chars[i]);
                    i += 1;
                }
                prec = Some(p.parse().unwrap_or(0));
            }
        }
        if i >= chars.len() {
            out.push_str("%!(NOVERB)");
            break;
        }
        let verb = chars[i];
        i += 1;
        if verb == '%' {
            out.push('%');
            continue;
        }
        if ai >= args.len() {
            out.push_str(&format!("%!{}(MISSING)", verb));
            continue;
        }
        let s = args[ai].to_string();
        ai += 1;
        let signed = |n: String| -> String {
            if (plus) && !n.starts_with('-') {
                format!("+{}", n)
            } else if space && !n.starts_with('-') {
                format!(" {}", n)
            } else {
                n
            }
        };
        let rendered = match verb {
            'v' | 's' | 'T' | 'p' | 't' => {
                let mut r = s;
                if verb == 's' || verb == 'v' {
                    if let Some(p) = prec {
                        r = r.chars().take(p).collect();
                    }
                }
                pad(r, width, minus, false)
            }
            'q' => pad(format!("{:?}", s), width, minus, false),
            'd' => {
                let n = match s.parse::<i128>() {
                    Ok(n) => n.to_string(),
                    Err(_) => s.clone(),
                };
                pad(signed(n), width, minus, zero)
            }
            'x' | 'X' | 'o' | 'b' | 'O' => {
                let body = match s.parse::<i128>() {
                    Ok(n) => {
                        let neg = n < 0;
                        let a = n.unsigned_abs();
                        let t = match verb {
                            'x' => format!("{}{:x}", if sharp { "0x" } else { "" }, a),
                            'X' => format!("{}{:X}", if sharp { "0X" } else { "" }, a),
                            'o' => format!("{}{:o}", if sharp { "0" } else { "" }, a),
                            'O' => format!("0o{:o}", a),
                            _ => format!("{:b}", a),
                        };
                        if neg {
                            format!("-{}", t)
                        } else {
                            t
                        }
                    }
                    Err(_) => {
                        // string / bytes -> hex of the bytes
                        let h: String = if verb == 'X' {
                            s.bytes().map(|b| format!("{:02X}", b)).collect()
                        } else {
                            s.bytes().map(|b| format!("{:02x}", b)).collect()
                        };
                        h
                    }
                };
                pad(signed(body), width, minus, zero)
            }
            'c' => {
                let r = s.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or(s);
                pad(r, width, minus, false)
            }
            'U' => {
                let n = s.parse::<u32>().unwrap_or(0);
                pad(format!("U+{:04X}", n), width, minus, false)
            }
            'f' | 'F' | 'e' | 'E' | 'g' | 'G' => match s.parse::<f64>() {
                Ok(v) => {
                    let body = if v.is_infinite() {
                        if v > 0.0 { "+Inf".to_string() } else { "-Inf".to_string() }
                    } else if v.is_nan() {
                        "NaN".to_string()
                    } else {
                        match verb {
                            'f' | 'F' => format!("{:.*}", prec.unwrap_or(6), v),
                            'e' => go_exp(v, prec.unwrap_or(6), false),
                            'E' => go_exp(v, prec.unwrap_or(6), true),
                            _ => match prec {
                                Some(p) => format!("{:.*}", p, v),
                                None => format!("{}", v),
                            },
                        }
                    };
                    let body = if v.is_infinite() && !plus { body.trim_start_matches('+').to_string() } else { body };
                    pad(signed(body), width, minus, zero && v.is_finite())
                }
                Err(_) => pad(s, width, minus, false),
            },
            other => format!("%!{}({})", other, s),
        };
        out.push_str(&rendered);
    }
    if ai < args.len() {
        out.push_str("%!(EXTRA ");
        let extra: Vec<String> = args[ai..].iter().map(|a| a.to_string()).collect();
        out.push_str(&extra.join(", "));
        out.push(')');
    }
    out
}

/// Sprint formats using the default formats for its operands (spaces added between operands when neither is a string; approximated by always adding none like Go does for strings).
pub fn Sprint(args: &[&dyn std::fmt::Display]) -> String {
    args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join("")
}

/// Sprintln formats using the default formats; spaces are always added between operands and a newline is appended.
pub fn Sprintln(args: &[&dyn std::fmt::Display]) -> String {
    let mut s = args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" ");
    s.push('\n');
    s
}

/// Errorf formats according to a format specifier and returns the string as an error value.
pub fn Errorf(format: &str, args: &[&dyn std::fmt::Display]) -> anyhow::Error {
    anyhow::anyhow!(Sprintf(format, args))
}

/// Printf formats according to a format specifier and writes to standard output.
pub fn Printf(format: &str, args: &[&dyn std::fmt::Display]) {
    print!("{}", Sprintf(format, args));
}

/// Println formats using the default formats and writes to standard output.
pub fn Println(args: &[&dyn std::fmt::Display]) {
    print!("{}", Sprintln(args));
}

/// Print formats using the default formats and writes to standard output.
pub fn Print(args: &[&dyn std::fmt::Display]) {
    print!("{}", Sprint(args));
}

/// Fprintf formats according to a format specifier and writes to w.
pub fn Fprintf<W: std::io::Write>(w: &mut W, format: &str, args: &[&dyn std::fmt::Display]) -> std::io::Result<usize> {
    let s = Sprintf(format, args);
    w.write_all(s.as_bytes())?;
    Ok(s.len())
}

/// Fprintln formats using the default formats and writes to w.
pub fn Fprintln<W: std::io::Write>(w: &mut W, args: &[&dyn std::fmt::Display]) -> std::io::Result<usize> {
    let s = Sprintln(args);
    w.write_all(s.as_bytes())?;
    Ok(s.len())
}

/// Fprint formats using the default formats and writes to w.
pub fn Fprint<W: std::io::Write>(w: &mut W, args: &[&dyn std::fmt::Display]) -> std::io::Result<usize> {
    let s = Sprint(args);
    w.write_all(s.as_bytes())?;
    Ok(s.len())
}
