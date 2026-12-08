//! Unit tests of the private helpers of `quick`: the syntax error line, the Go spelling of OS errors and the type names.
use super::*;
use serde_json::json;

const LONG_LINE: &[u8] = b"{\"key\": \"a very long value that does not fit a short terminal\",}";

#[test]
fn terminal_columns_are_available_for_successful_nonzero_sizes() {
    assert_eq!(terminal_columns(0, 132), Some(132));
    assert_eq!(terminal_columns(0, 0), None);
    assert_eq!(terminal_columns(-1, 0), None);
}

#[test]
fn the_syntax_error_line_is_cut_to_the_terminal_width() {
    let end = LONG_LINE.len() as i64;
    // 13 columns go to the line number and the marker: a 20 column terminal keeps the last 7 bytes of the line
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(20)), "    1: inal\",}  <<<<");
    // an unknown width counts as 25 columns
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, None), "    1:  terminal\",}  <<<<");
}

#[test]
fn a_wide_or_a_tiny_terminal_shows_the_whole_line() {
    let end = LONG_LINE.len() as i64;
    let whole = format!("    1: {}  <<<<", String::from_utf8_lossy(LONG_LINE));
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(500)), whole, "the line fits");
    assert_eq!(format_json_syntax_error_width(LONG_LINE, end, Some(10)), whole, "no room for the line at all");
}

#[test]
fn carriage_returns_end_the_line_and_newlines_restart_it() {
    assert_eq!(format_json_syntax_error_width(b"a\r\nbbb", 6, None), "    1: a  <<<<");
    assert_eq!(format_json_syntax_error_width(b"a\nbb\nccc", 8, None), "    3: ccc  <<<<");
    assert_eq!(format_json_syntax_error_width(b"a\n\tb\n", 4, None), "    2:  \tb  <<<<", "a tab is written as a space and a tab");
    assert_eq!(format_json_syntax_error_width(b"abc", 0, None), "    1:   <<<<", "nothing is read before offset 0");
}

#[test]
fn the_offset_of_a_syntax_error_counts_the_bytes_read_up_to_the_offending_one() {
    let offset = |text: &[u8]| {
        let error = serde_json::from_slice::<serde_json::Value>(text).unwrap_err();
        json_offset(text, &error)
    };
    assert_eq!(offset(b"{\"a\":1,}"), 8);
    assert_eq!(offset(b"{\"a\": "), 6, "an unexpected end is the length of the input");
    assert_eq!(offset(b""), 0);
}

#[test]
fn os_errors_read_like_the_reference() {
    assert_eq!(wire_error_text(&std::io::Error::from(std::io::ErrorKind::NotFound)), "no such file or directory");
    assert_eq!(wire_error_text(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)), "permission denied");
    assert_eq!(wire_error_text(&std::io::Error::from_raw_os_error(21)), "is a directory");
    assert_eq!(wire_error_text(&std::io::Error::other("Éclair burnt")), "éclair burnt");
    assert_eq!(wire_error_text(&std::io::Error::other("")), "");
    let error = wire_open_error("/x/y", std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(error.to_string(), "open /x/y: permission denied");
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
}

#[test]
fn etcd_errors_name_the_endpoints() {
    let endpoints = vec!["http://a:2379".to_string(), "http://b:2379".to_string()];
    let deadline = etcd_error_for(&endpoints, &anyhow!("context deadline exceeded"));
    assert_eq!(deadline.to_string(), "etcd setup is unreachable, please check your endpoints [http://a:2379 http://b:2379]");
    let other = etcd_error_for(&endpoints[..1], &anyhow!("denied"));
    assert_eq!(other.to_string(), "unexpected error denied returned by etcd setup, please check your endpoints [http://a:2379]");
}

#[test]
fn the_struct_name_is_the_last_path_segment() {
    struct Sample;
    assert_eq!(wire_struct_name::<Sample>(), "Sample");
    assert_eq!(wire_struct_name::<Vec<String>>(), "String", "a generic type names its last argument");
    assert_eq!(wire_struct_name::<u8>(), "u8");
}

#[test]
fn only_an_object_with_a_string_version_passes_the_check() {
    assert!(check_version(&json!({"version": "1", "more": 2}), "Cfg").is_ok());
    assert_eq!(check_version(&json!([1]), "Cfg").unwrap_err().to_string(), "interface must be struct type");
    assert_eq!(check_version(&json!({"name": "x"}), "Cfg").unwrap_err().to_string(), "struct \u{2018}Cfg\u{2019} must have field \u{2018}Version\u{2019}");
    assert_eq!(
        check_version(&json!({"version": 1}), "Cfg").unwrap_err().to_string(),
        "\u{2018}Version\u{2019} field in struct \u{2018}Cfg\u{2019} must be a string type"
    );
}

#[derive(Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
struct VersionedSettings {
    version: String,
    label: String,
    limits: std::collections::BTreeMap<String, i64>,
    peers: Vec<String>,
}

struct SettingsStore {
    key: &'static str,
    contents: Result<Option<&'static [u8]>>,
}

#[async_trait::async_trait]
impl ConfigStore for SettingsStore {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        assert_eq!(key, self.key);
        match &self.contents {
            Ok(contents) => Ok(contents.map(<[u8]>::to_vec)),
            Err(error) => Err(anyhow!(error.to_string())),
        }
    }

    fn endpoints(&self) -> Vec<String> {
        vec!["https://metadata.example:2379".into()]
    }
}

#[test]
fn stored_config_loads_legacy_field_casing_and_merges_repeat_maps() {
    let config = br#"{
        "VERSION": "31", "Label": "edge", "LABEL": "archive",
        "limits": {"read": 6}, "LIMITS": {"write": 3},
        "peers": ["rack-a", "rack-b"], "retired": {"enabled": true}
    }"#;
    let store = Some(Arc::new(SettingsStore { key: "legacy/config.json", contents: Ok(Some(config)) }));
    let mut settings = VersionedSettings::default();
    load_config("legacy/config.json", &store, &mut settings).unwrap();
    assert_eq!(settings.version, "31");
    assert_eq!(settings.label, "archive");
    assert_eq!(settings.limits, [("read".into(), 6), ("write".into(), 3)].into());
    assert_eq!(settings.peers, ["rack-a", "rack-b"]);
}

#[test]
fn missing_and_unreachable_store_keys_return_distinct_errors() {
    let key = "legacy/config.json";
    let missing = Some(Arc::new(SettingsStore { key, contents: Ok(None) }));
    let error = load_config(key, &missing, &mut VersionedSettings::default()).unwrap_err();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);

    let offline = Some(Arc::new(SettingsStore { key, contents: Err(anyhow!("context deadline exceeded")) }));
    let error = load_config(key, &offline, &mut VersionedSettings::default()).unwrap_err();
    assert!(error.to_string().contains("etcd setup is unreachable"));
    assert!(error.to_string().contains("https://metadata.example:2379"));
}

#[test]
fn local_config_reads_a_file_and_reports_missing_and_malformed_input() {
    use crate::fixtures::FixtureFile;

    let store: Option<Arc<SettingsStore>> = None;
    let mut settings = VersionedSettings::default();
    let fixture = FixtureFile::new(br#"{"version":"31","label":"local"}"#);
    load_config(fixture.path(), &store, &mut settings).unwrap();
    assert_eq!(settings.label, "local");

    let missing = format!("{}-missing", fixture.path());
    let error = load_config(&missing, &store, &mut settings).unwrap_err();
    assert_eq!(error.to_string(), format!("open {missing}: no such file or directory"));

    let broken = FixtureFile::new(b"{\n\"version\": }\n");
    let error = load_config(broken.path(), &store, &mut settings).unwrap_err();
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("syntax error") && diagnostic.contains("2:") && diagnostic.contains("<<<<"),
        "{diagnostic}"
    );
    assert_eq!(settings.label, "local");

    let null = FixtureFile::new(b"null");
    load_config(null.path(), &store, &mut settings).unwrap();
    assert_eq!(settings.version, "31");
    assert_eq!(settings.label, "local");
}

#[test]
fn quick_type_errors_identify_expected_container_elements() {
    for (json, expected) in [
        (br#"{"version":"31","peers":true}"#.as_slice(), "[]string"),
        (br#"{"version":"31","limits":false}"#, "map[string]int"),
        (br#"{"version":"31","limits":{"read":0.3}}"#, "int"),
        (br#"{"version":"31","label":4}"#, "string"),
        (br#"["31"]"#, "quick.VersionedSettings"),
    ] {
        let error = unmarshal::<VersionedSettings>(json).unwrap_err();
        assert!(error.to_string().contains(&format!("Go '{expected}' type")), "{error}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn json_syntax_diagnostics_use_the_output_terminal_width() {
    use std::process::{Command, Stdio};

    const CHILD: &str = "S3LITE_CONFIG_QUICK_PTY_CHILD";
    if let Some(expected) = std::env::var_os(CHILD) {
        let columns = expected.to_str().unwrap().parse::<i64>().unwrap();
        let width = (columns != 0).then_some(columns);
        assert_eq!(terminal_width(), width);
        let offset = LONG_LINE.len() as i64;
        assert_eq!(
            format_json_syntax_error(LONG_LINE, offset),
            format_json_syntax_error_width(LONG_LINE, offset, width)
        );
        return;
    }

    for columns in [0, 20] {
        let (_master, slave) = terminal_with_width(columns);
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pkg::quick::tests::json_syntax_diagnostics_use_the_output_terminal_width",
                "--nocapture",
            ])
            .env(CHILD, columns.to_string())
            .stdout(Stdio::from(slave))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[cfg(target_os = "linux")]
fn terminal_with_width(columns: u16) -> (std::os::fd::OwnedFd, std::os::fd::OwnedFd) {
    use std::os::fd::{FromRawFd, OwnedFd};

    let geometry = libc::winsize { ws_row: 24, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: successful openpty initializes both descriptors and reads the supplied geometry.
    let rc = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &geometry) };
    assert_eq!(rc, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: these are distinct owned descriptors returned by openpty.
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}
