//! s3lite-hash keeps private copies of the header names it reads (it cannot depend on the HTTP crate, same rank).
//! The copies must stay byte-identical to the originals in `internal::http`.
use s3lite_api::internal::http as orig;
use s3lite_hash::internal::headers as copy;

#[test]
fn header_names_of_the_hash_crate_equal_the_http_ones() {
    let pairs = [
        (copy::CONTENT_MD5, orig::CONTENT_MD5),
        (copy::AMZ_TRAILER, orig::AMZ_TRAILER),
        (copy::AMZ_CHECKSUM_ALGO, orig::AMZ_CHECKSUM_ALGO),
        (copy::AMZ_CHECKSUM_CRC32, orig::AMZ_CHECKSUM_CRC32),
        (copy::AMZ_CHECKSUM_CRC32_C, orig::AMZ_CHECKSUM_CRC32_C),
        (copy::AMZ_CHECKSUM_SHA1, orig::AMZ_CHECKSUM_SHA1),
        (copy::AMZ_CHECKSUM_SHA256, orig::AMZ_CHECKSUM_SHA256),
        (copy::AMZ_CHECKSUM_CRC64_NVME, orig::AMZ_CHECKSUM_CRC64_NVME),
        (copy::AMZ_CHECKSUM_MODE, orig::AMZ_CHECKSUM_MODE),
        (copy::AMZ_CHECKSUM_TYPE, orig::AMZ_CHECKSUM_TYPE),
        (copy::AMZ_CHECKSUM_TYPE_FULL_OBJECT, orig::AMZ_CHECKSUM_TYPE_FULL_OBJECT),
        (copy::AMZ_CHECKSUM_TYPE_COMPOSITE, orig::AMZ_CHECKSUM_TYPE_COMPOSITE),
    ];
    for (mine, theirs) in pairs {
        assert_eq!(mine, theirs);
    }
}
