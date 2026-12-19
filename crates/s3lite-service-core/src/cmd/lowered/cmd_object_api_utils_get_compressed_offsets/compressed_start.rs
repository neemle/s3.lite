use crate::cmd::HostPorts;
use crate::cmd::lowered::compression_index_decrypt::ObjectInfoCompressionIndex;
use crate::cmd::lowered::stored_transform::stored_transform;
use anyhow::{Context, Result};
use s3lite_crypto::internal::crypto;
use s3lite_ports::ports::transform::CompressionFormat;
use s3lite_stored_model::{CompressedPart, ReadPlan};
use s3lite_types::cmd::ObjectInfo;
use std::borrow::Cow;

/// Where a ranged read of a compressed object starts: in the stored (compressed) stream and in the decompressed one.
#[derive(Default)]
pub struct CompressedStart {
    pub compressed_offset: i64,
    pub part_skip: i64,
    pub first_part_index: usize,
    pub decrypt_skip: i64,
    pub sequence_number: u32,
}

/// The stored and the client size of the parts a read from `offset` needs: those up to and including the one that holds
/// it. The parts behind it are not looked at: the writer of a multipart upload leaves the client size of a part it does
/// not know as -1. An object without part records is one stream of its stored size and of its recorded client size.
///
/// The sizes added up all fit in an i64, which is what the offsets the plan answers with are bounded by.
fn part_sizes(oi: &ObjectInfo, offset: i64) -> Result<Vec<(u64, u64)>> {
    let unsigned = |size: i64| u64::try_from(size).with_context(|| format!("a negative size ({size}) of a compressed object"));
    if oi.parts.is_empty() {
        return Ok(vec![(unsigned(oi.size)?, unsigned(oi.get_actual_size()?)?)]);
    }
    let mut sizes = Vec::new();
    let (mut stored_total, mut reached) = (0i64, 0i64);
    for part in &oi.parts {
        sizes.push((unsigned(part.size)?, unsigned(part.actual_size)?));
        (stored_total, reached) = stored_total
            .checked_add(part.size)
            .zip(reached.checked_add(part.actual_size))
            .context("the sizes of a compressed object do not fit")?;
        if reached > offset {
            break;
        }
    }
    Ok(sizes)
}

/// The parts for the transformation; the part `at` carries its opened index.
fn parts_of<'index>(sizes: &[(u64, u64)], indexed: Option<(usize, &'index [u8])>) -> Vec<CompressedPart<'index>> {
    sizes
        .iter()
        .enumerate()
        .map(|(position, &(stored_size, actual_size))| CompressedPart {
            stored_size,
            actual_size,
            index: indexed.filter(|(at, _)| *at == position).map(|(_, index)| index),
        })
        .collect()
}

/// The index of the part the read starts in, opened: decrypted when the object is encrypted and the request headers are at
/// hand, as stored otherwise; None when it cannot be opened.
async fn opened_index<'stored>(
    config: HostPorts<'static>,
    oi: &ObjectInfo,
    stored_index: &'stored [u8],
    decrypt_headers: Option<&::http::HeaderMap>,
) -> Option<Cow<'stored, [u8]>> {
    match decrypt_headers.filter(|_| crypto::is_encrypted(&oi.user_defined).1) {
        Some(headers) => oi.compression_index_decrypt(config, stored_index, headers).await.ok().map(Cow::Owned),
        None => Some(Cow::Borrowed(stored_index)),
    }
}

/// The first plan finds the part the read starts in; its index is loaded, and the read is planned again if the index tells
/// where to start inside the part. An index that cannot be opened leaves the start at the part.
async fn plan_read(
    config: HostPorts<'static>,
    oi: &ObjectInfo,
    sizes: &[(u64, u64)],
    offset: u64,
    decrypt_headers: Option<&::http::HeaderMap>,
) -> Result<ReadPlan> {
    let encrypted = crypto::is_encrypted(&oi.user_defined).1;
    let transform = stored_transform();
    let plan = transform.plan_compressed_read(&parts_of(sizes, None), encrypted, offset)?;
    let stored_index = oi.parts.get(plan.first_part).map_or(&[][..], |part| part.index.as_slice());
    if plan.skip_content == 0 || stored_index.is_empty() {
        return Ok(plan);
    }
    match opened_index(config, oi, stored_index, decrypt_headers).await {
        // (the same parts and offset the first plan was made of, now with an index: what is refused was refused before)
        Some(index) => transform.plan_compressed_read(&parts_of(sizes, Some((plan.first_part, &index[..]))), encrypted, offset).map_err(anyhow::Error::from),
        None => Ok(plan),
    }
}

impl CompressedStart {
    // Returns the compressed offset which should be skipped.
    // If encrypted offsets are adjusted for encrypted block headers/trailers.
    // Since de-compression is after decryption encryption overhead is only added to compressedOffset.
    // `decrypt_headers` is Some(request headers) when the stored part index is encrypted and must be decrypted
    // (awaited) before use, None when the index is stored in the clear.
    // The arithmetic is the transformation's; an index that cannot be opened or read leaves the start at the part.
    pub async fn locate(config: HostPorts<'static>, oi: &ObjectInfo, offset: i64, decrypt_headers: Option<&::http::HeaderMap>) -> Result<CompressedStart> {
        let sizes = part_sizes(oi, offset)?;
        let offset = u64::try_from(offset).with_context(|| format!("a negative offset ({offset}) into a compressed object"))?;
        let plan = plan_read(config, oi, &sizes, offset, decrypt_headers).await?;
        // (the plan is bounded by the sizes of the parts, whose totals are checked to fit in an i64 by part_sizes)
        let signed = |size: u64| size as i64;
        Ok(CompressedStart {
            compressed_offset: signed(plan.stored_offset),
            part_skip: signed(plan.skip_content),
            first_part_index: plan.first_part,
            decrypt_skip: signed(plan.skip_stream),
            sequence_number: plan.sequence,
        })
    }
}
