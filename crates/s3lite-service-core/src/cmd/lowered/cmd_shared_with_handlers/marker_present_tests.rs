use super::*;
use std::path::PathBuf;

struct MarkerFile(PathBuf);

impl MarkerFile {
    fn write(contents: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-pod-labels-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for MarkerFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn helm_version_comes_from_the_chart_label_and_other_labels_are_ignored() {
    let file = MarkerFile::write(b"app=\"s3lite\"\nchart=\"s3lite-5.3.1\"\nmanaged-by=\"Helm\"\n");
    assert_eq!(get_helm_version(file.path()), "s3lite-5.3.1");

    let unlabelled = MarkerFile::write(b"app=\"s3lite\"\nmanaged-by=\"Helm\"\n");
    assert!(get_helm_version(unlabelled.path()).is_empty());
    let unreadable_label = MarkerFile::write(b"app=\"\xff\"\n");
    assert!(get_helm_version(unreadable_label.path()).is_empty());
    assert!(get_helm_version(&format!("{}.missing", file.path())).is_empty());
}

#[test]
fn deployment_markers_distinguish_the_present_file_from_missing_paths() {
    let marker = MarkerFile::write(b"");
    let missing = format!("{}.missing", marker.path());
    assert!(container_marker_present(&[&missing, marker.path()]));
    assert!(bosh_marker_present(marker.path()));
    assert!(!bosh_marker_present(&missing));
    assert_eq!(container_marker_present(&[&missing]), env::is_set("S3LITE_ACCESS_KEY_FILE"));
}

#[test]
fn an_unreadable_marker_path_does_not_identify_a_deployment() {
    let config = MarkerFile::write(b"app=\"s3lite\"");
    let blocked_path = format!("{}/labels", config.path());
    assert!(!container_marker_present(&[&blocked_path]));
    assert!(!bosh_marker_present(&blocked_path));
    assert!(get_helm_version(&blocked_path).is_empty());
}

#[test]
fn blank_label_lines_do_not_hide_the_chart_version() {
    let labels = MarkerFile::write(b"app=\"storage\"\n\nchart=\"s3lite-5.3.1\"\n");
    assert_eq!(get_helm_version(labels.path()), "s3lite-5.3.1");
}

#[test]
fn an_official_release_version_parses_while_a_local_build_label_does_not() {
    let release = "2026-11-30T11:00:00Z";
    assert_eq!(srv_version_to_release_time(release).unwrap(), Timestamp::parse_rfc3339(release).unwrap());
    assert!(srv_version_to_release_time("development").is_err());
}

#[test]
fn a_kubernetes_deployment_needs_no_container_marker_to_be_orchestrated() {
    use crate::cmd::lowered::cmd_shared_with_handlers::constants::orchestration_present;

    assert!(orchestration_present(true, || panic!("Kubernetes already identifies the deployment")));
    assert!(orchestration_present(false, || true));
    assert!(!orchestration_present(false, || false));
}
