//! Every version body the server's decoder refuses, the codec of the metadata port refuses with the same words. Each
//! byte of the bodies the server writes is changed in turn, and the record is framed with its checksum again.
use super::metadata_port::{framed, open, records, three_versions};
use super::*;
use crate::cmd::xl_storage::metadata_format::metadata_format;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, Version};
use s3lite_types::cmd::XlMetaV2Version;

fn server_refusal(body: &[u8]) -> Option<String> {
    let read = XlMetaV2Version::default().unmarshal_v(3, body).map(|_| ());
    read.err().map(|error| error.to_string())
}

/// The refusal the codec reports for the first version of the record, when it has the server's words.
fn codec_refusal(format: &impl MetadataFormat, record: &[u8]) -> Option<String> {
    let journal = format.decode(record).unwrap();
    match &journal.versions[0].version {
        Version::Unreadable(found) => match &found.reason {
            MetadataError::Refused(words) => Some(words.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn changed(body: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    let replaced = (0..body.len()).flat_map(move |at| {
        [0x00, 0x7f, 0x80, 0x90, 0xa1, 0xc0, 0xc1, 0xc4, 0xd3, 0xff].map(|byte| {
            let mut out = body.to_vec();
            out[at] = byte;
            out
        })
    });
    let cut = (0..body.len()).map(move |length| body[..length].to_vec());
    replaced.chain(cut)
}

#[tokio::test]
async fn a_body_the_server_refuses_is_refused_with_the_same_words() {
    let (drive, _dir) = open("metadata-bodies").await;
    let format = metadata_format(drive.host.xl_meta_settings());
    let written = records(&three_versions(&drive));
    let mut refused = 0;
    for (header, body) in &written {
        for damaged in changed(body) {
            let mut block = vec![3, 3, 1, 0xc4, header.len() as u8];
            block.extend_from_slice(header);
            block.push(0xc5);
            block.extend_from_slice(&(damaged.len() as u16).to_be_bytes());
            block.extend_from_slice(&damaged);
            let expected = server_refusal(&damaged);
            refused += usize::from(expected.is_some());
            let found = codec_refusal(&format, &framed(3, &block, &[]));
            assert_eq!(found, expected, "body {damaged:02x?}");
        }
    }
    assert!(refused > 0);
}
