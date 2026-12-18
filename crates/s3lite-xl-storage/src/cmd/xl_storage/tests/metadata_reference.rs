//! Cleaning as the server's own types do it, the reference the cleaning through the metadata port is compared with.
use super::metadata_port::server_meta;
use super::*;
use s3lite_types::cmd::XlMetaV2Version;

/// The names of the data the versions hold, read with the server's own decoder.
fn server_names(xl: &XlMetaV2) -> crate::prelude::Result<Vec<String>> {
    let text = |id: [u8; 16]| uuid::Uuid::from_bytes(id).to_string();
    let mut names = Vec::new();
    for found in xl.versions.iter().filter(|found| found.header.type_.0 != 2) {
        let mut version = XlMetaV2Version::default();
        version.unmarshal_v(3, &found.meta)?;
        if found.header.type_.0 == 1 {
            let object = version
                .object_v2
                .ok_or_else(|| anyhow::anyhow!("obj.ObjectV2 unexpectedly nil"))?;
            let id = object.version_id;
            names.push(text(object.data_dir));
            names.push(if id == [0; 16] { "null".to_string() } else { text(id) });
        } else if found.header.type_.0 == 3 {
            let object = version
                .object_v1
                .ok_or_else(|| anyhow::anyhow!("obj.ObjectV1 unexpectedly nil"))?;
            names.push(object.data_dir.clone());
        }
    }
    Ok(names)
}

/// Cleaning as the server's own types do it: its loader, its names, its removal and its writer.
pub(super) fn server_cleaning(drive: &XlStorage, dir: &UnitDir, record: &[u8]) -> crate::prelude::Result<()> {
    if !s3lite_types::cmd::is_xl2_v1_format(record) {
        return Ok(());
    }
    let mut xl = server_meta(drive);
    xl.load_or_convert(record)?;
    let names = server_names(&xl)?;
    for entry in std::fs::read_dir(dir.child("photos/old")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if entry.path().is_dir() && uuid::Uuid::parse_str(&name).is_ok() && !names.contains(&name) {
            std::fs::remove_dir_all(entry.path()).unwrap();
        }
    }
    let (keys, listed) = xl.data.list();
    listed?;
    let mut stale: std::collections::HashSet<String> = keys.into_iter().collect();
    for name in &names {
        stale.remove(name);
    }
    let stale: Vec<&str> = stale.iter().map(String::as_str).collect();
    if !stale.is_empty() && xl.data.remove(&stale) {
        std::fs::write(dir.child("photos/old/xl.meta"), xl.append_to(Vec::new())?).unwrap();
    }
    Ok(())
}
