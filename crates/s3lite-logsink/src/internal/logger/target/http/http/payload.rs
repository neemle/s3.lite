
// Payload is one webhook request body: `count` events encoded in `bytes`, sent with the given content type.
pub struct Payload<'a> {
    pub bytes: &'a [u8],
    pub count: isize,
    pub content_type: &'a str,
}
