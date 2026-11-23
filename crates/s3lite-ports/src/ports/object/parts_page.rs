
// PartsPage selects a page of the parts listing of an upload.
#[derive(Clone, Copy, Debug)]
pub struct PartsPage {
    pub part_number_marker: i32,
    pub max_parts: i32,
}
