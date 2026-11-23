use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;

/// How struct types are named in messages: the Go package.
pub(crate) struct Names {
    pub pkg: String,
}

impl Names {
/// The package a Rust type belongs to in the Go tree: `crate::cmd::file::T` is `cmd.T`, `crate::internal::config::T` is
    /// `config.T`, a type at the root of a crate (a test binary) is `main.T`.
    pub(crate) fn for_type<T: ?Sized>() -> Names {
        Names::of_path(std::any::type_name::<T>())
    }

/// The package of the type with the (module) path `path`.
    fn of_path(path: &str) -> Names {
        let segs: Vec<&str> = path.split("::").collect();
        let pkg = match segs.as_slice() {
            // crate::internal::config::T: the package is the module below `internal`
            [_, "internal" | "pkg" | "vendor", package, _, ..] => (*package).to_string(),
            [_, package, _, ..] => (*package).to_string(),
            _ => "main".to_string(),
        };
        Names { pkg }
    }

pub(super) fn struct_name(&self, name: &str) -> String {
        format!("{}.{}", self.pkg, name)
    }
}
