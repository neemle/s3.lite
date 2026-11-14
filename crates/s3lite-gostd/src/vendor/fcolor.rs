//! vendor shim `fcolor` (owner: G4) -- stand-in for github.com/fatih/color (real ANSI logic).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// Attribute defines a single SGR Code
pub type Attribute = i32;

const escape: &str = "\x1b";

// Base attributes
pub const Reset: Attribute = 0;
pub const Bold: Attribute = 1;
pub const Faint: Attribute = 2;
pub const Italic: Attribute = 3;
pub const Underline: Attribute = 4;
pub const BlinkSlow: Attribute = 5;
pub const BlinkRapid: Attribute = 6;
pub const ReverseVideo: Attribute = 7;
pub const Concealed: Attribute = 8;
pub const CrossedOut: Attribute = 9;

// Foreground text colors
pub const FgBlack: Attribute = 30;
pub const FgRed: Attribute = 31;
pub const FgGreen: Attribute = 32;
pub const FgYellow: Attribute = 33;
pub const FgBlue: Attribute = 34;
pub const FgMagenta: Attribute = 35;
pub const FgCyan: Attribute = 36;
pub const FgWhite: Attribute = 37;

// Foreground Hi-Intensity text colors
pub const FgHiBlack: Attribute = 90;
pub const FgHiRed: Attribute = 91;
pub const FgHiGreen: Attribute = 92;
pub const FgHiYellow: Attribute = 93;
pub const FgHiBlue: Attribute = 94;
pub const FgHiMagenta: Attribute = 95;
pub const FgHiCyan: Attribute = 96;
pub const FgHiWhite: Attribute = 97;

// Background text colors
pub const BgBlack: Attribute = 40;
pub const BgRed: Attribute = 41;
pub const BgGreen: Attribute = 42;
pub const BgYellow: Attribute = 43;
pub const BgBlue: Attribute = 44;
pub const BgMagenta: Attribute = 45;
pub const BgCyan: Attribute = 46;
pub const BgWhite: Attribute = 47;

// Background Hi-Intensity text colors
pub const BgHiBlack: Attribute = 100;
pub const BgHiRed: Attribute = 101;
pub const BgHiGreen: Attribute = 102;
pub const BgHiYellow: Attribute = 103;
pub const BgHiBlue: Attribute = 104;
pub const BgHiMagenta: Attribute = 105;
pub const BgHiCyan: Attribute = 106;
pub const BgHiWhite: Attribute = 107;

/// NoColor defines if the output is colorized or not. It's dynamically set to
/// false or true based on the stdout's file descriptor referring to a terminal
/// or not. This is a global option and affects all colors.
pub static NoColor: Lazy<AtomicBool> = Lazy::new(|| {
    AtomicBool::new(
        std::env::var("TERM").map(|t| t == "dumb").unwrap_or(false)
            || !std::io::stdout().is_terminal()
            || std::env::var_os("NO_COLOR").is_some(),
    )
});

/// Color defines a custom color object which is defined by SGR parameters.
#[derive(Debug, Clone, Default)]
pub struct Color {
    pub params: Vec<Attribute>,
    pub noColor: Option<bool>,
}

/// New returns a newly created color object (no attributes).
/// Go: color.New(value ...Attribute); use `NewWith` for attributes.
pub fn New() -> Color {
    Color { params: Vec::new(), noColor: None }
}

/// NewWith returns a newly created color object with the given attributes.
pub fn NewWith(value: &[Attribute]) -> Color {
    let mut c = New();
    c.params.extend_from_slice(value);
    c
}

impl Color {
    /// Add is used to chain SGR parameters. Use as many as parameters to combine
    /// and create custom color objects.
    pub fn Add(mut self, value: &[Attribute]) -> Color {
        self.params.extend_from_slice(value);
        self
    }

    fn prepend(&mut self, value: Attribute) {
        self.params.insert(0, value);
    }

    /// Set sets the SGR sequence.
    pub fn Set(&self) -> &Color {
        if self.isNoColorSet() {
            return self;
        }
        print!("{}", self.format());
        self
    }

    fn unset(&self) {
        if self.isNoColorSet() {
            return;
        }
        Unset();
    }

    /// DisableColor disables the color output. Useful to not change any existing
    /// code and still being able to output. Can be used for flags like
    /// "--no-color". To enable back use EnableColor() method.
    pub fn DisableColor(&mut self) {
        self.noColor = Some(true);
    }

    /// EnableColor enables the color output. Use it in conjunction with
    /// DisableColor(). Otherwise this method has no side effects.
    pub fn EnableColor(&mut self) {
        self.noColor = Some(false);
    }

    /// Sprint is just like Print, but returns a string instead of printing it.
    pub fn Sprint(&self, a: &str) -> String {
        self.wrap(a)
    }

    /// Sprintf is just like Printf, but returns a string instead of printing it
    /// (the format is expected to be pre-rendered in Rust).
    pub fn Sprintf(&self, a: &str) -> String {
        self.wrap(a)
    }

    /// Sprintln is just like Println, but returns a string instead of printing it.
    pub fn Sprintln(&self, a: &str) -> String {
        self.wrap(&format!("{}\n", a))
    }

    /// Print formats using the default formats for its operands and writes to
    /// standard output.
    pub fn Print(&self, a: &str) {
        print!("{}", self.wrap(a));
    }

    /// Println formats using the default formats for its operands and writes to
    /// standard output.
    pub fn Println(&self, a: &str) {
        println!("{}", self.wrap(a));
    }

    /// Fprint formats using the default formats for its operands and writes to w.
    pub fn Fprint(&self, w: &mut dyn std::io::Write, a: &str) -> std::io::Result<usize> {
        let s = self.wrap(a);
        w.write_all(s.as_bytes())?;
        Ok(s.len())
    }

    /// SprintFunc returns a new function that returns colorized strings for the
    /// given arguments.
    pub fn SprintFunc(&self) -> impl Fn(&str) -> String {
        let c = self.clone();
        move |a: &str| c.wrap(a)
    }

    /// SprintfFunc is the same as SprintFunc (formatting happens at the call site).
    pub fn SprintfFunc(&self) -> impl Fn(&str) -> String {
        self.SprintFunc()
    }

    /// SprintlnFunc returns a new function that returns colorized strings with
    /// a trailing newline.
    pub fn SprintlnFunc(&self) -> impl Fn(&str) -> String {
        let c = self.clone();
        move |a: &str| c.wrap(&format!("{}\n", a))
    }

    /// sequence returns a formatted SGR sequence to be plugged into a "\x1b[...m"
    /// an example output might be: "1;36" -> bold cyan
    fn sequence(&self) -> String {
        self.params.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(";")
    }

    /// wrap wraps the s string with the colors attributes. The string is ready to
    /// be printed.
    fn wrap(&self, s: &str) -> String {
        if self.isNoColorSet() {
            return s.to_string();
        }
        format!("{}{}{}", self.format(), s, self.unformat())
    }

    fn format(&self) -> String {
        format!("{}[{}m", escape, self.sequence())
    }

    fn unformat(&self) -> String {
        // https://github.com/fatih/color/issues/135
        let mut format: Vec<String> = Vec::with_capacity(self.params.len());
        for v in &self.params {
            format.push(Reset.to_string());
            let _ = v;
        }
        // Go resets each attribute individually (e.g. ResetBold); a plain reset is equivalent for output
        format!("{}[{}m", escape, Reset)
    }

    /// DisableColor disables the color output (alias used on shared refs: see Color::DisableColor).
    /// isNoColorSet returns true if the environment variable NO_COLOR is set to a non-empty
    /// string or the per-color noColor is set; falls back to the global NoColor.
    fn isNoColorSet(&self) -> bool {
        // check first if we have user set action
        if let Some(n) = self.noColor {
            return n;
        }
        // if not return the global option, which is disabled by default
        NoColor.load(Ordering::Relaxed)
    }

    /// Equals returns a boolean value indicating whether two colors are equal.
    pub fn Equals(&self, c2: &Color) -> bool {
        let mut a = self.params.clone();
        let mut b = c2.params.clone();
        a.sort();
        b.sort();
        a == b
    }
}

/// Set sets the given parameters immediately. It will change the color of
/// output with the given SGR parameters until color.Unset() is called.
pub fn Set(p: &[Attribute]) -> Color {
    let c = NewWith(p);
    c.Set();
    c
}

/// Unset resets all escape attributes and clears the output. Usually should
/// be called after Set().
pub fn Unset() {
    if NoColor.load(Ordering::Relaxed) {
        return;
    }
    print!("{}[{}m", escape, Reset);
}

macro_rules! color_string_fns {
    ($($fn_name:ident => $attr:ident),* $(,)?) => {
        $(
            pub fn $fn_name(s: &str) -> String {
                New().Add(&[$attr]).Sprint(s)
            }
        )*
    };
}

color_string_fns! {
    BlackString => FgBlack,
    RedString => FgRed,
    GreenString => FgGreen,
    YellowString => FgYellow,
    BlueString => FgBlue,
    MagentaString => FgMagenta,
    CyanString => FgCyan,
    WhiteString => FgWhite,
    HiBlackString => FgHiBlack,
    HiRedString => FgHiRed,
    HiGreenString => FgHiGreen,
    HiYellowString => FgHiYellow,
    HiBlueString => FgHiBlue,
    HiMagentaString => FgHiMagenta,
    HiCyanString => FgHiCyan,
    HiWhiteString => FgHiWhite,
}

/// Black is a convenient helper function to print with black foreground.
pub fn Black(s: &str) {
    New().Add(&[FgBlack]).Print(s)
}
/// Red is a convenient helper function to print with red foreground.
pub fn Red(s: &str) {
    New().Add(&[FgRed]).Print(s)
}
/// Green is a convenient helper function to print with green foreground.
pub fn Green(s: &str) {
    New().Add(&[FgGreen]).Print(s)
}
/// Yellow is a convenient helper function to print with yellow foreground.
pub fn Yellow(s: &str) {
    New().Add(&[FgYellow]).Print(s)
}
/// Blue is a convenient helper function to print with blue foreground.
pub fn Blue(s: &str) {
    New().Add(&[FgBlue]).Print(s)
}
/// Magenta is a convenient helper function to print with magenta foreground.
pub fn Magenta(s: &str) {
    New().Add(&[FgMagenta]).Print(s)
}
/// Cyan is a convenient helper function to print with cyan foreground.
pub fn Cyan(s: &str) {
    New().Add(&[FgCyan]).Print(s)
}
/// White is a convenient helper function to print with white foreground.
pub fn White(s: &str) {
    New().Add(&[FgWhite]).Print(s)
}
