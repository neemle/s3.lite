
/// Site - holds site info - name and region.
#[derive(Debug, Clone, Default)]
pub struct Site {
    pub name: String,
    pub region: String,
}

impl Site {
/// Update safe update the new site name and region
    pub fn update(&mut self, n: Site) {
        self.name = n.name;
        self.region = n.region;
    }

/// Name returns currently configured site name
    pub fn name(&self) -> String {
        self.name.clone()
    }

/// Region returns currently configured site region
    pub fn region(&self) -> String {
        self.region.clone()
    }
}
