use crate::*;

/// Fills one page of the sorted uploads, starting after the upload ID marker.
pub(super) fn fill_uploads_page(result: &mut ListMultipartsInfo, uploads: &[MultipartInfo], upload_id_marker: &str) {
    let mut upload_index = 0usize;
    if !upload_id_marker.is_empty() {
        upload_index = uploads.iter().position(|upload| upload.upload_id == upload_id_marker).map_or(uploads.len(), |position| position + 1);
    }
    while upload_index < uploads.len() {
        result.uploads.push(uploads[upload_index].clone());
        result.next_upload_id_marker = uploads[upload_index].upload_id.clone();
        upload_index += 1;
        if result.uploads.len() as i32 == result.max_uploads {
            break;
        }
    }

    result.is_truncated = upload_index < uploads.len();

    if !result.is_truncated {
        result.next_key_marker = String::new();
        result.next_upload_id_marker = String::new();
    }
}
