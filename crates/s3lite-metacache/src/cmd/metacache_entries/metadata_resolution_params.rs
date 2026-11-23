use s3lite_types::cmd::XlMetaV2ShallowVersion;

#[derive(Default)]
pub struct MetadataResolutionParams {
    pub dir_quorum: i32, // Number if disks needed for a directory to 'exist'.
    pub obj_quorum: i32, // Number of disks needed for an object to 'exist'.

    // An optimization request only an 'n' amount of versions from xl.meta
    // to avoid resolving all versions to figure out the latest 'version'
    // for ListObjects, ListObjectsV2
    pub requested_versions: i32,

    pub bucket: String, // Name of the bucket. Used for generating cached fileinfo.
    pub strict: bool,   // Versions must match exactly, including all metadata.

    // Reusable slice for resolution
    pub candidates: Vec<Vec<XlMetaV2ShallowVersion>>,
}
