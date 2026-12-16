//! The header of a version in its three forms, with the errors of the server's decoder.
use anyhow::{Error, Result, anyhow};
use s3lite_msgp as msgp;
use s3lite_stored_model::StoredHeader;

const FIELDS: [u32; 3] = [4, 5, 7];

fn exact<'record, const LENGTH: usize>(bytes: &'record [u8], name: &str) -> Result<([u8; LENGTH], &'record [u8])> {
    let mut value = [0; LENGTH];
    let rest = msgp::wrap(msgp::read_exact_bytes(bytes, &mut value), &[name])?;
    Ok((value, rest))
}

/// A byte of the header; the current form names the type of the field inside the name of the field.
fn byte<'record>(bytes: &'record [u8], form: u8, kind: &str, name: &str) -> Result<(u8, &'record [u8])> {
    let read = msgp::read_uint8_bytes(bytes);
    let read = if form == 3 { msgp::wrap(read, &[kind]) } else { read };
    msgp::wrap(read, &[name])
}

fn counts<'record>(header: &mut StoredHeader, bytes: &'record [u8]) -> Result<&'record [u8]> {
    let (parity, rest) = msgp::wrap(msgp::read_uint8_bytes(bytes), &["EcN"])?;
    let (data, rest) = msgp::wrap(msgp::read_uint8_bytes(rest), &["EcM"])?;
    (header.parity, header.data) = (parity, data);
    Ok(rest)
}

fn fields(bytes: &[u8], form: u8) -> Result<StoredHeader> {
    let mut header = StoredHeader::default();
    let (id, rest) = exact(bytes, "VersionID")?;
    let (modified_ns, mut rest) = msgp::wrap(msgp::read_int64_bytes(rest), &["ModTime"])?;
    (header.id, header.modified_ns) = (id, modified_ns);
    if form > 1 {
        (header.signature, rest) = exact(rest, "Signature")?;
    }
    let (kind, rest) = byte(rest, form, "VersionType", "Type")?;
    let (flags, rest) = byte(rest, form, "xlFlags", "Flags")?;
    (header.kind, header.flags) = (kind, flags);
    if form == 3 {
        counts(&mut header, rest)?;
    }
    Ok(header)
}

pub(super) fn decode(bytes: &[u8], form: u8) -> Result<StoredHeader> {
    let wanted = form.checked_sub(1).and_then(|at| FIELDS.get(usize::from(at)));
    let Some(&wanted) = wanted else {
        return Err(anyhow!("unknown xlHeaderVersion: {form}"));
    };
    let (got, rest) = msgp::read_array_header_bytes(bytes)?;
    if got != wanted {
        return Err(Error::new(msgp::ArrayError { wanted, got }));
    }
    fields(rest, form)
}

pub(super) fn encode(header: &StoredHeader) -> Vec<u8> {
    let out = msgp::append_array_header(Vec::new(), FIELDS[2]);
    let out = msgp::append_bytes(out, &header.id);
    let out = msgp::append_int64(out, header.modified_ns);
    let out = msgp::append_bytes(out, &header.signature);
    let out = msgp::append_uint8(out, header.kind);
    let out = msgp::append_uint8(out, header.flags);
    msgp::append_uint8(msgp::append_uint8(out, header.parity), header.data)
}
