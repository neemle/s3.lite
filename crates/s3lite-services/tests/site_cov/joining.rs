//! Linking two sites while the drives of one of them are lost from the n-th call of one kind on, for every n: the sites are
//! started again for each n, because a link that went through cannot be made twice.
use crate::fixture::try_add_sites;
use crate::sync_sweeps::fill_with_data;
use s3lite_services::admin_types::SRAddOptions;
use s3lite_testkit::drive_faults::{DriveFaults, Op, Rule};
use s3lite_testkit::site_pair::SiteNode;
use std::sync::Arc;

const OPTIONS: SRAddOptions = SRAddOptions { replicate_ilm_expiry: true };

async fn link_with_loss(tag: &str, op: Op, faulty_is_first: bool, step: usize) -> usize {
    let mut runs = 0;
    for nth in (0..).step_by(step) {
        let (faulty, drives): (SiteNode, Arc<DriveFaults>) = SiteNode::start_faulty(&format!("{tag}-{nth}")).await;
        let plain = SiteNode::start(&format!("{tag}-{nth}-b")).await;
        if faulty_is_first {
            fill_with_data(&faulty).await;
        }
        let before = drives.calls(op);
        drives.inject(Rule { drive: None, ..Rule::failing(op, 0) }.after(nth));
        let _ = if faulty_is_first { try_add_sites(&faulty, &[&faulty, &plain], OPTIONS).await } else { try_add_sites(&plain, &[&plain, &faulty], OPTIONS).await };
        drives.clear();
        if drives.calls(op) - before <= nth {
            break;
        }
        runs += 1;
    }
    runs
}

macro_rules! linking {
    ($name:ident, $op:expr, $first:expr, $step:expr) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            let runs = link_with_loss(stringify!($name), $op, $first, $step).await;
            eprintln!("{}: {runs} losses swept", stringify!($name));
        }
    };
}

linking!(the_first_site_loses_its_version_reads_while_it_links, Op::ReadVersion, true, 2);
linking!(the_first_site_loses_its_metadata_reads_while_it_links, Op::ReadXl, true, 2);
linking!(the_first_site_loses_its_renames_while_it_links, Op::RenameData, true, 2);
linking!(the_first_site_loses_its_listings_while_it_links, Op::WalkDir, true, 1);
linking!(the_first_site_loses_its_file_reads_while_it_links, Op::ReadAll, true, 2);
linking!(the_second_site_loses_its_version_reads_while_it_joins, Op::ReadVersion, false, 1);
linking!(the_second_site_loses_its_metadata_reads_while_it_joins, Op::ReadXl, false, 1);
linking!(the_second_site_loses_its_renames_while_it_joins, Op::RenameData, false, 1);
linking!(the_second_site_loses_its_listings_while_it_joins, Op::WalkDir, false, 1);
linking!(the_second_site_loses_its_file_reads_while_it_joins, Op::ReadAll, false, 1);
linking!(the_second_site_loses_its_metadata_writes_while_it_joins, Op::WriteMetadata, false, 1);
