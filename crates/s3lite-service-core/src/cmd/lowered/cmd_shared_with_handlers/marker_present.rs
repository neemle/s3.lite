use crate::cmd::{
    VERSION, internal_log_if,
};
use s3lite_types::cmd::os_is_not_exist;
use std::io::BufRead;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use anyhow::{Error, Result};
use s3lite_xl_storage::cmd::open;
use s3lite_time::Timestamp;
use chrono::{DateTime, Utc};
use crate::internal::logger;
use s3lite_kernel::pkg::env;
use std::sync::Arc;

// Whether one of the files that a container runtime creates exists; with none of them the container specific environment
// decides. An error other than a missing file is logged and counts as no container.
pub fn container_marker_present(env_files: &[&str]) -> bool {
    let mut err: Option<Error> = None;
    for envfile in env_files {
        match std::fs::metadata(envfile) {
            Ok(_) => {
                return true;
            }
            Err(error) => {
                err = Some(error.into());
            }
        }
    }
    if err.as_ref().is_some_and(os_is_not_exist) {
        // if none of the files are present we may be running inside
        // CRI-O, Containerd etc..
        // Fallback to our container specific ENVs if they are set.
        return env::is_set("S3LITE_ACCESS_KEY_FILE");
    }

    // Log error, as we will not propagate it to caller
    internal_log_if(&GLOBAL_CONTEXT, err.as_ref(), &[]);

    err.is_none()
}

// IsDCOS returns true if s3.lite is running in DCOS.
pub fn is_dcos() -> bool {
    // http://mesos.apache.org/documentation/latest/docker-containerizer/
    // Mesos docker containerizer sets this value
    !env::get_value("MESOS_CONTAINER_NAME", "").is_empty()
}

// IsKubernetes returns true if s3.lite is running in kubernetes.
pub fn is_kubernetes() -> bool {
    // Kubernetes env used to validate if we are
    // indeed running inside a kubernetes pod
    // is KUBERNETES_SERVICE_HOST
    // https://github.com/kubernetes/kubernetes/blob/master/pkg/kubelet/kubelet_pods.go#L541
    !env::get_value("KUBERNETES_SERVICE_HOST", "").is_empty()
}

// IsBOSH returns true if s3.lite is deployed from a bosh package
pub fn is_bosh() -> bool {
    // "/var/vcap/bosh" exists in BOSH deployed instance.
    bosh_marker_present("/var/vcap/bosh")
}

// Whether the marker file of a BOSH deployed instance exists; an error other than a missing file is logged and counts as no.
pub fn bosh_marker_present(marker: &str) -> bool {
    let res = std::fs::metadata(marker);
    let err: Option<Error> = res.err().map(std::convert::Into::into);
    if err.as_ref().is_some_and(os_is_not_exist) {
        return false;
    }

    // Log error, as we will not propagate it to caller
    internal_log_if(&GLOBAL_CONTEXT, err.as_ref(), &[]);

    err.is_none()
}

// s3.lite Helm chart uses DownwardAPIFile to write pod label info to /podinfo/labels
// More info: https://kubernetes.io/docs/tasks/inject-data-application/downward-api-volume-expose-pod-information/#store-pod-fields
// Check if this is Helm package installation and report helm chart version
pub fn get_helm_version(helm_info_file_path: &str) -> String {
    // Read the file exists.
    let helm_info_file = match open(&s3lite_xl_storage::host::DefaultXlStorageHost::new(), helm_info_file_path) {
        Ok(f) => f,
        Err(error) => {
            // Log errors and return "" as s3.lite can be deployed
            // without Helm charts as well.
            if !os_is_not_exist(&error) {
                let req_info = Arc::new(logger::ReqInfo::default());
                req_info.append_tags("helmInfoFilePath", helm_info_file_path);
                let ctx = logger::set_req_info(&GLOBAL_CONTEXT, req_info);
                internal_log_if(&ctx, Some(&error), &[]);
            }
            return String::new();
        }
    };
    // defer helmInfoFile.Close()
    let scanner = std::io::BufReader::new(helm_info_file);
    for line in scanner.lines() {
        let Ok(line) = line else { break };
        if let Some((label, version)) = line.split_once('=')
            && matches!(label, "chart" | "helm.sh/chart") {
            return version.trim_matches('"').to_string();
        }
    }

    String::new()
}

// IsSourceBuild - returns if this binary is a non-official build from
// source code.
pub fn is_source_build() -> bool {
    let error = srv_version_to_release_time(VERSION).err();
    error.is_some()
}

// IsPCFTile returns if server is running in PCF
pub fn is_pcf_tile() -> bool {
    !env::get_value("S3LITE_PCF_TILE_VERSION", "").is_empty()
}

// srvVersionToReleaseTime - parses a standard official release
// s3.lite version string.
//
// An official binary's version string is the release time formatted
// with RFC3339 (in UTC) - e.g. `2017-09-29T19:16:56Z`
pub fn srv_version_to_release_time(version: &str) -> Result<Timestamp> {
    Ok(Timestamp(DateTime::parse_from_rfc3339(version)?.with_timezone(&Utc))) // time.Parse(time.RFC3339, version)
}

#[cfg(test)]
#[path = "marker_present_tests.rs"]
mod marker_present_tests;
