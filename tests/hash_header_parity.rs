//! s3lite-hash keeps private copies of the header names it reads (it cannot depend on the HTTP crate, same rank).
//! The copies must stay byte-identical to the originals in `internal::http`.
use s3lite_api::internal::http as orig;
use s3lite_hash::internal::headers as copy;

#[test]
fn header_names_of_the_hash_crate_equal_the_http_ones() {
    let pairs = [
        (copy::ContentMD5, orig::ContentMD5),
        (copy::AmzTrailer, orig::AmzTrailer),
        (copy::AmzChecksumAlgo, orig::AmzChecksumAlgo),
        (copy::AmzChecksumCRC32, orig::AmzChecksumCRC32),
        (copy::AmzChecksumCRC32C, orig::AmzChecksumCRC32C),
        (copy::AmzChecksumSHA1, orig::AmzChecksumSHA1),
        (copy::AmzChecksumSHA256, orig::AmzChecksumSHA256),
        (copy::AmzChecksumCRC64NVME, orig::AmzChecksumCRC64NVME),
        (copy::AmzChecksumMode, orig::AmzChecksumMode),
        (copy::AmzChecksumType, orig::AmzChecksumType),
        (copy::AmzChecksumTypeFullObject, orig::AmzChecksumTypeFullObject),
        (copy::AmzChecksumTypeComposite, orig::AmzChecksumTypeComposite),
    ];
    for (mine, theirs) in pairs {
        assert_eq!(mine, theirs);
    }
}
