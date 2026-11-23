
/// check_valid_bucket_name - s3utils.CheckValidBucketName of S3 client (the error is its message).
pub fn check_valid_bucket_name(bucket_name: &str) -> std::result::Result<(), String> {
    if bucket_name.trim() == "" {
        return Err("Bucket name cannot be empty".to_string());
    }
    if bucket_name.contains('/') || bucket_name.contains('\\') {
        return Err("Bucket name cannot contain path separators".to_string());
    }
    if bucket_name == "." || bucket_name == ".." {
        return Err("Bucket name cannot be a relative path element".to_string());
    }
    if bucket_name.len() < 3 {
        return Err("Bucket name cannot be shorter than 3 characters".to_string());
    }
    if bucket_name.len() > 63 {
        return Err("Bucket name cannot be longer than 63 characters".to_string());
    }
    if is_ip_address(bucket_name) {
        return Err("Bucket name cannot be an ip address".to_string());
    }
    if bucket_name.contains("..") || bucket_name.contains(".-") || bucket_name.contains("-.") {
        return Err("Bucket name contains invalid characters".to_string());
    }
    if !has_bucket_name_characters(bucket_name) {
        return Err("Bucket name contains invalid characters".to_string());
    }
    Ok(())
}

/// is_ip_address - four dot separated groups of decimal digits.
fn is_ip_address(text: &str) -> bool {
    let groups: Vec<&str> = text.split('.').collect();
    groups.len() == 4 && groups.iter().all(|group| !group.is_empty() && group.bytes().all(|byte| byte.is_ascii_digit()))
}

/// has_bucket_name_characters - letters and digits, with '.', '-', '_' and ':' allowed between the first and the
/// last character.
fn has_bucket_name_characters(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b':'))
}
