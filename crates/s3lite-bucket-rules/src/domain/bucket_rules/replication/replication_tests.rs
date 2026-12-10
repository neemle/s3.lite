use super::*;
use std::io::{self, Read};

mod replication_xml_round_trips;
mod replication_rule_validation;
mod replication_filter_and_status;

const ARCHIVE_ARN: &str = "arn:s3lite:replication::archive";
const DISASTER_ARN: &str = "arn:s3lite:replication::disaster";

fn destination(arn: &str) -> Destination {
    super::destination::parse_destination(arn).unwrap()
}

fn rule(priority: i32, arn: &str, prefix: &str) -> Rule {
    Rule {
        priority,
        id: format!("replica-{priority}"),
        status: ENABLED.into(),
        destination: destination(arn),
        filter: Filter {
            prefix: prefix.into(),
            ..Default::default()
        },
        delete_marker_replication: DeleteMarkerReplication {
            status: DISABLED.into(),
        },
        delete_replication: DeleteReplication {
            status: DISABLED.into(),
        },
        source_selection_criteria: SourceSelectionCriteria {
            replica_modifications: ReplicaModifications { status: ENABLED.into() },
        },
        ..Default::default()
    }
}

fn tag(key: &str, value: &str) -> Tag {
    Tag {
        key: key.into(),
        value: value.into(),
    }
}
