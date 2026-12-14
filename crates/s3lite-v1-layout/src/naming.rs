/// What the operator set about names, as given.
#[derive(Debug, Clone, Copy)]
pub struct NamingSettings<'setting> {
    pub vendor: &'setting str,
    pub system_directory: Option<&'setting str>,
    pub internal_prefix: Option<&'setting str>,
}
