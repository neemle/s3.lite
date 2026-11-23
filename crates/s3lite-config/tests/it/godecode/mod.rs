//! The Go-style decoder behind `quick::LoadConfig`: one probe type per serde `Deserializer` entry point, decoded from a
//! valid document, from a null, and (inside a slice or a map) from the wrong JSON kind, which names the Go type.
use crate::godecode::any::Any;
use crate::godecode::fails::Fails;
use crate::godecode::keys_only::KeysOnly;
use crate::godecode::lazy::Lazy;

macro_rules! kind {
    ($name:ident, |$d:ident| $call:expr_2021) => {
        #[derive(Debug, Default, PartialEq)]
        pub struct $name;
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_unit()
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>($d: D) -> Result<Self, D::Error> {
                $call.map(|_| $name)
            }
        }
    };
}

mod no_etcd;
mod any;
mod lazy;
mod keys_only;
mod holder;
mod kind_type;
mod slice_case;
mod quiet;
mod quiet_visitor;
mod k_enum_bad;
mod fails;

use no_etcd::{NoEtcd};
use holder::{Holder};
use slice_case::{SliceCase};
use quiet::{Quiet};
use quiet_visitor::{QuietVisitor};
use k_enum_bad::{KEnumBad};

use crate::common::scratch;
use s3lite_config::pkg::quick;
use serde::{Deserialize, Serialize, de};
use serde::de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

kind!(KAny, |deserializer| deserializer.deserialize_any(Any));

kind!(KBool, |deserializer| deserializer.deserialize_bool(Any));

kind!(KI8, |deserializer| deserializer.deserialize_i8(Any));

kind!(KI16, |deserializer| deserializer.deserialize_i16(Any));

kind!(KI32, |deserializer| deserializer.deserialize_i32(Any));

kind!(KI64, |deserializer| deserializer.deserialize_i64(Any));

kind!(KU8, |deserializer| deserializer.deserialize_u8(Any));

kind!(KU16, |deserializer| deserializer.deserialize_u16(Any));

kind!(KU32, |deserializer| deserializer.deserialize_u32(Any));

kind!(KU64, |deserializer| deserializer.deserialize_u64(Any));

kind!(KF32, |deserializer| deserializer.deserialize_f32(Any));

kind!(KF64, |deserializer| deserializer.deserialize_f64(Any));

kind!(KChar, |deserializer| deserializer.deserialize_char(Any));

kind!(KStr, |deserializer| deserializer.deserialize_str(Any));

kind!(KString, |deserializer| deserializer.deserialize_string(Any));

kind!(KBytes, |deserializer| deserializer.deserialize_bytes(Any));

kind!(KByteBuf, |deserializer| deserializer.deserialize_byte_buf(Any));

kind!(KOption, |deserializer| deserializer.deserialize_option(Any));

kind!(KUnit, |deserializer| deserializer.deserialize_unit(Any));

kind!(KUnitStruct, |deserializer| deserializer.deserialize_unit_struct("Marker", Any));

kind!(KNewtype, |deserializer| deserializer.deserialize_newtype_struct("Wrapper", Any));

kind!(KSeq, |deserializer| deserializer.deserialize_seq(Any));

kind!(KLazySeq, |deserializer| deserializer.deserialize_seq(Lazy));

kind!(KTuple, |deserializer| deserializer.deserialize_tuple(2, Any));

kind!(KTupleStruct, |deserializer| deserializer.deserialize_tuple_struct("Pair", 2, Any));

kind!(KMap, |deserializer| deserializer.deserialize_map(Any));

kind!(KMapKeys, |deserializer| deserializer.deserialize_map(KeysOnly));

kind!(KStruct, |deserializer| deserializer.deserialize_struct("Inner", &["a"], Any));

kind!(KEnum, |deserializer| deserializer.deserialize_enum("Color", &["Red"], Any));

kind!(KIdentifier, |deserializer| deserializer.deserialize_identifier(Any));

kind!(KIgnored, |deserializer| deserializer.deserialize_ignored_any(Any));

kind!(KFailing, |deserializer| deserializer.deserialize_i64(Fails));
