//! What the server does with a drive that the crate has to do too.

use crate::{RootEntry, V1Layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;

const RECORD: &str = concat!(
    r#"{"version":"1","format":"xl-single","id":"","#,
    r#""xl":{"version":"3","this":"a","sets":[["a"]],"distributionAlgo":"SIPMOD"}}"#,
);

fn directory(name: &str) -> RootEntry {
    RootEntry {
        name: name.to_string(),
        is_directory: true,
    }
}

#[test]
fn an_unknown_member_no_value_can_hold_is_refused() {
    for unknown in ["1e400", "\"\\ud800\""] {
        let record = RECORD.replacen('{', &format!("{{\"extra\":{unknown},"), 1);
        let read = V1Layout::default().decode_format(record.as_bytes());
        assert_eq!(read, Err(LayoutError::CorruptedFormat("not a format record")), "{unknown}");
    }
}

#[test]
fn marks_and_line_separators_are_written_escaped() {
    let layout = V1Layout::default();
    let marked = RECORD.replace("\"a\"", "\"<&>\u{2028}\u{2029}\"");
    let read = layout.decode_format(marked.as_bytes()).unwrap();
    let written = String::from_utf8(layout.encode_format(&read).unwrap()).unwrap();
    assert!(written.contains("\"\\u003c\\u0026\\u003e\\u2028\\u2029\""), "{written}");
    assert_eq!(layout.decode_format(written.as_bytes()), Ok(read));
}

#[test]
fn the_first_drive_with_a_directory_of_another_product_is_named_with_its_first_one() {
    let drives = [
        vec![directory(".s3lite.sys")],
        vec![directory(".zeta.sys"), directory(".acme.sys")],
        vec![directory(".beta.sys")],
    ];
    let found = V1Layout::foreign_directory("", &drives);
    assert_eq!(found, Some((1, ".acme.sys".to_string())));
    assert_eq!(V1Layout::foreign_directory("", &drives[..1]), None);
    assert_eq!(V1Layout::foreign_directory("acme", &[vec![directory(".acme.sys")]]), None);
}
