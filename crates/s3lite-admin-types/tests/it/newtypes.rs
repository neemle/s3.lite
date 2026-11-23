//! The string valued enums of the wire contract (Go `type X string`): constructors, conversions, comparisons, serde.
use s3lite_admin_types::ProfilerType;
use s3lite_admin_types::GroupStatus;
use s3lite_admin_types::SREntityType;
use s3lite_admin_types::SiteResyncOp;
use s3lite_admin_types::BktOp;
use s3lite_admin_types::SyncStatus;
use s3lite_admin_types::ServiceAction;
use s3lite_admin_types::QuotaType;
use s3lite_admin_types::ServiceType;
use s3lite_admin_types::AccountStatus;
use s3lite_admin_types::info::{
    PROFILER_BLOCK, PROFILER_CPU, PROFILER_CPUIO, PROFILER_GOROUTINES, PROFILER_MEM,
    PROFILER_MUTEX, PROFILER_THREADS, PROFILER_TRACE,
};
use base64::Engine as _;
use std::borrow::Cow;

fn text<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap()
}

/// One owned-string newtype: every conversion and comparison the contract offers.
macro_rules! owned_newtype {
    ($t:ty, $known:expr_2021) => {{
        let k: $t = <$t>::from_static($known);
        assert_eq!(k.as_str(), $known);
        assert_eq!(k.string(), $known);
        assert_eq!(k.to_string(), $known);
        assert!(!k.is_empty() && <$t>::default().is_empty());
        assert_eq!(<$t>::from($known), k);
        assert_eq!(<$t>::from(&String::from($known)), k);
        assert_eq!(<$t>::from(String::from($known)), k);
        assert_eq!(<$t>::from(Cow::Borrowed($known)), k);
        assert_eq!(String::from(k.clone()), $known);
        assert_eq!(AsRef::<str>::as_ref(&k), $known);
        assert!(k == *$known && k == $known && k == String::from($known));
        assert!(k != *"other" && k != "other" && k != String::from("other"));
        assert_eq!(text(&k), format!("\"{}\"", $known));
        assert_eq!(serde_json::from_str::<$t>(&text(&k)).unwrap(), k);
        assert_eq!(serde_json::from_str::<$t>("\"free-form\"").unwrap().as_str(), "free-form");
        assert!(serde_json::from_str::<$t>("1").is_err());
        assert!(<$t>::default() < k);
    }};
}

#[test]
fn owned_string_newtypes() {
    owned_newtype!(ServiceType, "replication");
    owned_newtype!(QuotaType, "hard");
    owned_newtype!(ServiceAction, "restart");
    owned_newtype!(SyncStatus, "enable");
    owned_newtype!(BktOp, "make-with-versioning");
    owned_newtype!(SiteResyncOp, "start");
    owned_newtype!(SREntityType, "bucket");
    owned_newtype!(AccountStatus, "enabled");
    owned_newtype!(GroupStatus, "disabled");
}

#[test]
fn profiler_types_convert_from_names() {
    for (n, profiler) in [
        ("cpu", PROFILER_CPU),
        ("cpuio", PROFILER_CPUIO),
        ("mem", PROFILER_MEM),
        ("block", PROFILER_BLOCK),
        ("mutex", PROFILER_MUTEX),
        ("trace", PROFILER_TRACE),
        ("threads", PROFILER_THREADS),
        ("goroutines", PROFILER_GOROUTINES),
    ] {
        assert_eq!(ProfilerType::from(n), profiler);
        assert_eq!(ProfilerType::from(n.to_string()), profiler);
        assert_eq!(serde_json::from_str::<ProfilerType>(&format!("\"{n}\"")).unwrap(), profiler);
    }
    assert_eq!(ProfilerType::from("heap").as_str(), "heap");
    assert_eq!(ProfilerType::from(String::from("heap2")).as_str(), "heap2");
}
