//! The helpers the services share with the handlers: the events of the start of the node, the errors a start retries, the
//! checks of the copy and of the multipart checksums, the zip streams of the admin exports, the user agent and the checks of
//! the deployment (container, orchestrator, helm chart), and the bucket calls on the drives of the node.

mod part_upload;
mod zip_an;
mod bucket_that;
mod constants;
mod kept_sink;
mod closed_sink;
mod failing_source;
mod deployment_environment;
mod temp_file;

pub use bucket_that::embed_file_in_zip;

use part_upload::{at, exports_archive, exports_bytes, options};
use bucket_that::{versioned};
use constants::{CRC32_HEADER, DEPLOYMENT_VARIABLES};
use kept_sink::{KeptSink};
use closed_sink::{ClosedSink};
use failing_source::{FailingSource};
use deployment_environment::{DeploymentEnvironment};
use temp_file::{TempFile};
