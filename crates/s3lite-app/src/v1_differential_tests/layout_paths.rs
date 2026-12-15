//! Stored names and paths: folder objects, object and upload directories, system places.

use s3lite_kernel::domain::kernel::objnames::{decode_dir_object, encode_dir_object};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{LayoutError, SystemPlace};
use s3lite_types::domain::types::get_sha256_hash;
use s3lite_v1_layout::V1Layout;

const SOUND_KEYS: [&str; 6] = ["a", "a/b", "dir/", "a/b/", "uni/ünï/файл.txt", "x__XLDIR__y"];
/// Keys the server's path join rewrites and the crate refuses.
const UNCLEAN_KEYS: [&str; 5] = ["a//b", "a/./b", "a/x/../b", "../x", "/a"];

#[test]
fn both_store_a_sound_key_under_the_same_name_and_read_it_back() {
    let layout = V1Layout::default();
    for key in SOUND_KEYS {
        let stored = layout.stored_name(key).unwrap();
        assert_eq!(stored, encode_dir_object(key), "{key}");
        assert_eq!(layout.object_key(&stored), decode_dir_object(&stored), "{key}");
    }
}

#[test]
fn both_put_a_sound_object_into_the_same_directory() {
    let layout = V1Layout::default();
    for key in SOUND_KEYS {
        let old = path_join(&["bucket", &encode_dir_object(key)]);
        assert_eq!(layout.object_directory("bucket", key), Ok(old), "{key}");
    }
}

#[test]
fn difference_the_crate_refuses_names_the_server_cleans() {
    let layout = V1Layout::default();
    for key in UNCLEAN_KEYS {
        let old = path_join(&["bucket", &encode_dir_object(key)]);
        assert!(!old.is_empty(), "{key}");
        let new = layout.object_directory("bucket", key);
        assert_eq!(new, Err(LayoutError::InvalidPath), "{key}");
    }
}

#[test]
fn both_name_the_system_places_alike() {
    let layout = V1Layout::default();
    let old = SysDirs::standard();
    let places = [
        (SystemPlace::Multipart, old.multipart().to_string()),
        (SystemPlace::Trash, old.trash().to_string()),
        (SystemPlace::Config, old.config().to_string()),
        (SystemPlace::Buckets, String::from(old.buckets())),
        (SystemPlace::FormatRecord, format!("{}/format.json", old.meta())),
    ];
    for (place, expected) in places {
        assert_eq!(layout.system_path(place), expected, "{place:?}");
    }
}

#[test]
fn both_put_an_upload_of_a_sound_key_into_the_same_directory() {
    let layout = V1Layout::default();
    let upload = layout.upload_name([7; 16], 1_700_000_000_000_000_000);
    let multipart = SysDirs::standard().multipart().to_string();
    for key in ["a", "a/b", "uni/ünï/файл.txt"] {
        let hash = get_sha256_hash(path_join(&["bucket", key]).as_bytes());
        let old = path_join(&[&multipart, &hash, &upload]);
        assert_eq!(layout.upload_directory("bucket", key, &upload), Ok(old), "{key}");
    }
}
