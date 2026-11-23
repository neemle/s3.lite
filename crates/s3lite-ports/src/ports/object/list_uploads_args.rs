
// ListUploadsArgs - arguments of the multipart uploads listing.
#[derive(Clone, Copy, Debug)]
pub struct ListUploadsArgs<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub key_marker: &'a str,
    pub upload_id_marker: &'a str,
    pub delimiter: &'a str,
    pub max_uploads: i32,
}
