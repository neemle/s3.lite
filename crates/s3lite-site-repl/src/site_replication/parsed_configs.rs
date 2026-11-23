
/// The parsed bucket configurations of the sites, `None` for a site that has none or whose configuration does not parse.
pub(super) struct ParsedConfigs<Config> {
    pub(super) parsed: Vec<Option<Config>>,
}

impl<Config> ParsedConfigs<Config> {
pub(super) fn new(site_count: usize) -> Self {
        Self { parsed: (0..site_count).map(|_| None).collect() }
    }

pub(super) fn has(&self, site_index: usize) -> bool {
        self.parsed[site_index].is_some()
    }

pub(super) fn count(&self) -> i32 {
        self.parsed.iter().filter(|config| config.is_some()).count() as i32
    }
}
