use super::*;
use std::io::{self, Read};

#[test]
fn versioning_exclusions_suspend_objects_and_folder_markers() {
    let document = br#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status><ExcludedPrefixes><Prefix>scratch/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>temp-*/</Prefix></ExcludedPrefixes><ExcludeFolders>true</ExcludeFolders></VersioningConfiguration>"#;
    let config = parse_config(&mut document.as_slice()).unwrap();
    assert!(config.enabled());
    assert!(!config.suspended());
    assert!(config.prefixes_excluded());
    assert!(config.prefix_enabled(""));
    assert!(!config.prefix_suspended(""));
    for key in ["scratch/report", "temp-user/data", "empty-folder/"] {
        assert!(!config.prefix_enabled(key), "{key}");
        assert!(config.prefix_suspended(key), "{key}");
        assert!(config.versioned(key), "{key}");
    }
    assert!(config.prefix_enabled("archive/report"));
    assert!(config.versioned("archive/report"));
    assert!(!config.prefix_suspended("archive/report"));
    let serialized = quick_xml::se::to_string(&config).unwrap();
    assert_eq!(parse_config(&mut serialized.as_bytes()).unwrap(), config);

    let normal = Versioning {
        status: ENABLED.into(),
        ..Default::default()
    };
    assert!(!normal.prefixes_excluded());
    assert!(normal.prefix_enabled("folder/"));
    assert!(!normal.prefix_suspended("folder/"));
    let folders = Versioning {
        exclude_folders: true,
        ..normal
    };
    assert!(folders.prefixes_excluded());
    assert!(folders.prefix_enabled("folder/object"));
}

#[test]
fn versioning_rejects_unsupported_states_and_exclusion_counts() {
    let suspended = parse_config(
        &mut br#"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>"#.as_slice(),
    )
    .unwrap();
    assert!(suspended.suspended() && !suspended.enabled());
    assert!(!suspended.prefix_enabled("archive/report"));
    assert!(suspended.prefix_suspended("archive/report"));
    assert!(suspended.versioned("archive/report"));
    assert!(!Versioning::default().versioned("archive/report"));
    let exclusions = vec![
        ExcludedPrefix {
            prefix: "scratch/".to_owned()
        };
        10
    ];
    let mut enabled = Versioning {
        status: ENABLED.into(),
        excluded_prefixes: exclusions,
        ..Default::default()
    };
    enabled.ensure_valid().unwrap();
    enabled.excluded_prefixes.push(ExcludedPrefix {
        prefix: "tmp/".to_owned(),
    });
    let error = enabled.ensure_valid().unwrap_err();
    let typed = error.downcast_ref::<Error>().unwrap();
    assert_eq!(typed.clone().error(), "too many excluded prefixes");
    let suspended = Versioning {
        status: SUSPENDED.into(),
        ..enabled
    };
    assert_eq!(
        suspended.ensure_valid().unwrap_err().to_string(),
        "excluded prefixes extension supported only when versioning is enabled"
    );
    assert_eq!(Error { err: None }.error(), "versioning: cause <nil>");
    let unsupported = br#"<VersioningConfiguration><Status>Disabled</Status></VersioningConfiguration>"#;
    assert_eq!(
        parse_config(&mut unsupported.as_slice()).unwrap_err().to_string(),
        "unsupported Versioning status Disabled"
    );
    assert!(parse_config(&mut b"<VersioningConfiguration><Status>".as_slice()).is_err());
}

#[test]
fn versioning_preserves_read_errors() {
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("versioning configuration unavailable"))
        }
    }
    assert_eq!(
        parse_config(&mut Unreadable).unwrap_err().to_string(),
        "versioning configuration unavailable"
    );
}
