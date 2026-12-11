//! Names of stored data that follow the vendor name and are fixed per source line.
//!
//! Such a name is a `static` [`Ident`]: `static SECTION: Ident = Ident::brand("")` and the use is `SECTION.get()`. The text is
//! built from the process-global profile ([`super::vendor::active`]) the first time it is asked for and kept, so a read
//! afterwards is one atomic load and no formatting; the profile is installed at start, before any data is read. [`Ident::build`]
//! derives the same text from any profile (one test, two profiles).
//!
//! The form says where the vendor name goes and in which spelling; the rest of the name is written the way the stored format
//! spells it. Names a client or a peer sees do not follow the vendor name and are plain constants.
use super::vendor::{Vendor, active};
use std::fmt;
use std::sync::OnceLock;

/// Where the vendor name goes in a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// `x-{name}-{rest}`, e.g. `x-s3lite-multipart-checksum`.
    Header,
    /// `{name}{rest}`, e.g. `s3lite-redis-1`.
    Name,
    /// `{Title}{rest}`, e.g. `S3lite`.
    Title,
    /// `{Brand}{rest}` (see [`Vendor::brand`]).
    Brand,
}

/// A vendor-derived name, resolved once against the process-global profile.
pub struct Ident {
    form: Form,
    rest: &'static str,
    resolved: OnceLock<String>,
}

impl Ident {
    /// `x-{name}-{rest}` (lower-case metadata key); `rest` is what follows `x-<vendor>-`.
    pub const fn header(rest: &'static str) -> Self {
        Self::new(Form::Header, rest)
    }

    /// `{name}{rest}`; `rest` is what follows the vendor name.
    pub const fn name(rest: &'static str) -> Self {
        Self::new(Form::Name, rest)
    }

    /// `{Title}{rest}`; `rest` is what follows the vendor name.
    pub const fn title(rest: &'static str) -> Self {
        Self::new(Form::Title, rest)
    }

    /// `{Brand}{rest}`; `rest` is what follows the vendor name.
    pub const fn brand(rest: &'static str) -> Self {
        Self::new(Form::Brand, rest)
    }

    const fn new(form: Form, rest: &'static str) -> Self {
        Self { form, rest, resolved: OnceLock::new() }
    }

    /// The name under `vendor`.
    pub fn build(&self, vendor: &Vendor) -> String {
        let rest = self.rest;
        match self.form {
            Form::Header => format!("{}{rest}", vendor.header_prefix()),
            Form::Name => format!("{}{rest}", vendor.name()),
            Form::Title => format!("{}{rest}", vendor.title()),
            Form::Brand => format!("{}{rest}", vendor.brand()),
        }
    }

    /// The name under the process-global profile.
    pub fn text(&self) -> &str {
        self.resolved.get_or_init(|| self.build(active()))
    }

    /// The name under the process-global profile, for the code that needs a `'static` string.
    pub fn get(&'static self) -> &'static str {
        self.text()
    }
}

impl fmt::Display for Ident {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl fmt::Debug for Ident {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Ident").field(&self.text()).finish()
    }
}
