//! The JSON face of the scanner messages: the grid registry exchanges them as JSON, and the names there are the
//! same keys the msgp codec writes.
use super::*;

#[test]
fn the_json_names_of_the_scanner_messages_are_the_wire_keys() {
    let options = NsScannerOptions { disk_id: "d1".into(), scan_mode: 1, cache: None };
    assert_eq!(serde_json::to_string(&options).unwrap(), r#"{"id":"d1","m":1,"c":null}"#);
    assert_eq!(serde_json::to_string(&NsScannerResp::default()).unwrap(), r#"{"u":null,"f":null}"#);

    let back: NsScannerOptions = serde_json::from_str(r#"{"id":"d1","m":-1,"c":null}"#).unwrap();
    assert_eq!((back.disk_id.as_str(), back.scan_mode, back.cache.is_none()), ("d1", -1, true));
}