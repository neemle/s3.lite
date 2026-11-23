use crate::prelude::*;
use crate::*;
use crate::internal::hash;

/// The checksum of a completion: the type set when the upload started, and what the parts add up to.
pub struct CompletionChecksum {
    pub(super) checksum_type: hash::ChecksumType,
    pub(super) combined: Vec<u8>,
    pub(super) checksum: hash::Checksum,
}

impl CompletionChecksum {
/// Takes the checksum type set when the upload started and checks it against what the request wants.
    pub(super) fn start(bucket: &str, file_info: &FileInfo, options: &ObjectOptions) -> Result<Self> {
        let mut checksum_type = hash::ChecksumType::default();
        let recorded_algorithm = file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default();
        if !recorded_algorithm.is_empty() {
            checksum_type = hash::new_checksum_type(&recorded_algorithm, &file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default());
            Self::check_wanted(bucket, file_info, options, checksum_type | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART)?;
            checksum_type |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        }
        Ok(Self { checksum_type, combined: Vec::new(), checksum: hash::Checksum { type_: checksum_type, ..Default::default() } })
    }

/// Checks the checksum algorithm and type the request wants against the ones of the upload.
    fn check_wanted(bucket: &str, file_info: &FileInfo, options: &ObjectOptions, expected_type: hash::ChecksumType) -> Result<()> {
        if let Some(wanted) = &options.want_checksum {
            let provided_type = wanted.type_ | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
            if provided_type.base() != expected_type.base() {
                let mismatch = anyhow!("checksum algorithm mismatch. got {:?} expected {:?}", provided_type.string(), expected_type.string());
                return Err(InvalidArgument { bucket: bucket.to_string(), object: file_info.name.clone(), err: Some(mismatch.into()), ..Default::default() }.into());
            }
        }
        if !options.want_checksum_type.is_empty() && options.want_checksum_type != expected_type.obj_type() {
            return Err(complete_multipart_checksum_type_mismatch(&options.want_checksum_type, &expected_type.obj_type()));
        }
        Ok(())
    }

/// Checks the checksum the client sent for one part against the stored one and adds it to the combined checksum.
    pub(super) fn check_part(&mut self, part: &CompletePart, expected: &ObjectPartInfo) -> Result<()> {
        if !self.checksum_type.is_set() {
            return Ok(());
        }
        let type_name = self.checksum_type.string();
        let stored = expected.checksums.as_ref().and_then(|checksums| checksums.get(&type_name)).cloned().unwrap_or_default();
        if stored.is_empty() {
            return Err(InvalidPart { part_number: part.part_number, ..Default::default() }.into());
        }
        let supplied = Self::supplied_checksums(part);
        let got = supplied.get(&type_name).cloned().unwrap_or_default();
        // Full object completions may omit part checksums. Composite
        // completions may not. Any checksum that is supplied is still
        // validated, including one sent under the wrong algorithm.
        if supplied.values().all(String::is_empty) {
            if !self.checksum_type.full_object_requested() {
                return Err(missing_part_checksum(&type_name, part.part_number));
            }
        } else if got != stored {
            return Err(InvalidPart { part_number: part.part_number, exp_e_tag: stored, got_e_tag: got, ..Default::default() }.into());
        }
        let stored_checksum = match hash::new_checksum_string(&type_name, &stored) {
            Some(valid) if valid.valid() => valid,
            _ => return Err(InvalidPart { part_number: part.part_number, ..Default::default() }.into()),
        };
        if self.checksum_type.full_object_requested()
            && let Err(err) = self.checksum.add_part(stored_checksum.clone(), expected.actual_size)
        {
            return Err(InvalidPart { part_number: part.part_number, exp_e_tag: "<nil>".to_string(), got_e_tag: err.to_string(), ..Default::default() }.into());
        }
        self.combined.extend_from_slice(&stored_checksum.raw);
        Ok(())
    }

/// The checksums the client sent for a part, by algorithm.
    fn supplied_checksums(part: &CompletePart) -> HashMap<String, String> {
        HashMap::from([
            (hash::CHECKSUM_CRC32.string(), part.checksum_crc32.clone()),
            (hash::CHECKSUM_CRC32_C.string(), part.checksum_crc32_c.clone()),
            (hash::CHECKSUM_SHA1.string(), part.checksum_sha1.clone()),
            (hash::CHECKSUM_SHA256.string(), part.checksum_sha256.clone()),
            (hash::CHECKSUM_CRC64_NVME.string(), part.checksum_crc64_nvme.clone()),
        ])
    }

/// Compares the checksum the client wants with the one the parts add up to.
    pub(super) fn verify_wanted(&self, options: &ObjectOptions, part_count: usize) -> Result<()> {
        let Some(wanted) = &options.want_checksum else {
            return Ok(());
        };
        if self.checksum_type.full_object_requested() {
            if wanted.encoded != self.checksum.encoded {
                return Err(complete_multipart_checksum_mismatch(&self.checksum_type.string()));
            }
        } else if wanted.matches(&self.combined, part_count as i64).is_err() {
            // `matches` answers a mismatch of the value or of the number of parts, and nothing else.
            return Err(complete_multipart_checksum_mismatch(&self.checksum_type.string()));
        }
        Ok(())
    }

/// The checksum stored with the object, encrypted when the request asks for it; none for an upload without checksum.
    pub(super) fn object_checksum(&mut self, options: &ObjectOptions) -> Option<Vec<u8>> {
        if !self.checksum_type.is_set() {
            return None;
        }
        self.checksum_type |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        self.checksum.type_ = self.checksum_type;
        if !self.checksum_type.full_object_requested() {
            self.checksum = hash::new_checksum_from_data(self.checksum_type, &self.combined).unwrap_or_default();
        }
        let stored = self.checksum.append_to(Vec::new(), Some(&self.combined));
        Some(match &options.encrypt_fn {
            Some(encrypt_fn) => encrypt_fn("object-checksum", &stored),
            None => stored,
        })
    }
}
