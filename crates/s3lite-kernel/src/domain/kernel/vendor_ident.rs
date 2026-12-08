//! Names derived from the vendor that are fixed per source line: an HTTP header, a metadata key, an error code, a reserved URL
//! path, a metric namespace, a JSON key or another identifier of the server.
//!
//! A name that used to be a `const &str` is a `static` [`Ident`] now: `static DEPLOYMENT_ID: Ident = Ident::header("deployment-id")`
//! and the use is `DEPLOYMENT_ID.get()`. The text is built from the process-global profile ([`super::vendor::active`]) the first
//! time it is asked for and kept, so a read afterwards is one atomic load and no formatting; the profile is installed at boot,
//! before the first request is served. [`Ident::build`] derives the same text from any profile (one test, two profiles).
//!
//! The form says where the vendor name goes and in which spelling; the rest of the name is written the way the original spells
//! it, so that the profile of the original vendor yields the original name byte for byte.
use super::vendor::{Vendor, active};
use std::fmt;
use std::sync::OnceLock;

/// Where the vendor name goes in an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// `x-{name}-{rest}`, e.g. `x-s3lite-deployment-id`.
    Header,
    /// `X-{Title}-{rest}`, e.g. `X-S3lite-Replication-Ready`.
    HeaderCanonical,
    /// `X-Amz-Meta-{Title}-{rest}`: a user-metadata key of the vendor.
    AmzMeta,
    /// `X{Title}{rest}`, e.g. `XS3liteBackendDown`: an error code.
    ErrorCode,
    /// `{name}{rest}`, e.g. `s3lite_node`: a metric namespace, a JSON key or another identifier that starts with the name.
    Name,
    /// `/{name}{rest}`, e.g. `/s3lite/health`: a reserved URL path.
    Path,
    /// `{Title}{rest}`, e.g. `S3liteEnv`.
    Title,
    /// `{Brand}{rest}` (see [`Vendor::brand`]).
    Brand,
    /// `{NAME}{rest}`, e.g. `S3LITE`.
    Upper,
}

/// A vendor-derived name, resolved once against the process-global profile.
pub struct Ident {
    form: Form,
    rest: &'static str,
    resolved: OnceLock<String>,
}

impl Ident {
    /// `x-{name}-{rest}` (lower-case header or metadata key); `rest` is the original text after
    /// `x-<vendor>-`.
    pub const fn header(rest: &'static str) -> Self {
        Self::new(Form::Header, rest)
    }

    /// `X-{Title}-{rest}` (header-canonical spelling); `rest` is the original text after
    /// `X-<Vendor>-`.
    pub const fn header_canonical(rest: &'static str) -> Self {
        Self::new(Form::HeaderCanonical, rest)
    }

    /// `X-Amz-Meta-{Title}-{rest}` (user-metadata key); `rest` is the original text after
    /// `X-Amz-Meta-<Vendor>-`.
    pub const fn amz_meta(rest: &'static str) -> Self {
        Self::new(Form::AmzMeta, rest)
    }

    /// `X{Title}{rest}` (error code); `rest` is the original text after `X<Vendor>`.
    pub const fn error_code(rest: &'static str) -> Self {
        Self::new(Form::ErrorCode, rest)
    }

    /// `{name}{rest}`; `rest` is what follows the vendor name.
    pub const fn name(rest: &'static str) -> Self {
        Self::new(Form::Name, rest)
    }

    /// `/{name}{rest}` (reserved URL path); `rest` is what follows the vendor name.
    pub const fn path(rest: &'static str) -> Self {
        Self::new(Form::Path, rest)
    }

    /// `{Title}{rest}`; `rest` is what follows the vendor name.
    pub const fn title(rest: &'static str) -> Self {
        Self::new(Form::Title, rest)
    }

    /// `{Brand}{rest}`; `rest` is what follows the vendor name.
    pub const fn brand(rest: &'static str) -> Self {
        Self::new(Form::Brand, rest)
    }

    /// `{NAME}{rest}`; `rest` is what follows the vendor name.
    pub const fn upper(rest: &'static str) -> Self {
        Self::new(Form::Upper, rest)
    }

    const fn new(form: Form, rest: &'static str) -> Self {
        Self { form, rest, resolved: OnceLock::new() }
    }

    /// The name under `vendor`.
    pub fn build(&self, vendor: &Vendor) -> String {
        let rest = self.rest;
        match self.form {
            Form::Header => format!("{}{rest}", vendor.header_prefix()),
            Form::HeaderCanonical => format!("{}{rest}", vendor.header_prefix_canonical()),
            Form::AmzMeta => format!("X-Amz-Meta-{}-{rest}", vendor.title()),
            Form::ErrorCode => format!("{}{rest}", vendor.error_prefix()),
            Form::Name => format!("{}{rest}", vendor.name()),
            Form::Path => format!("/{}{rest}", vendor.name()),
            Form::Title => format!("{}{rest}", vendor.title()),
            Form::Brand => format!("{}{rest}", vendor.brand()),
            Form::Upper => format!("{}{rest}", vendor.upper()),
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

impl Vendor {
    /// The error code `rest` of this vendor (`XS3liteBackendDown` for `BackendDown`), for a code known only at run time.
    pub fn error_code(&self, rest: &str) -> String {
        format!("{}{rest}", self.error_prefix())
    }

    /// The part of `code` behind this vendor's error prefix (`BackendDown` for `XS3liteBackendDown`); `None` for a code that is
    /// not one of the vendor's own.
    pub fn strip_error_prefix<'c>(&self, code: &'c str) -> Option<&'c str> {
        code.strip_prefix(self.error_prefix())
    }
}

/// The error code `rest` under the process-global profile.
pub fn error_code(rest: &str) -> String {
    active().error_code(rest)
}
