use crate::domain::policy::resource::Resource;

/// IntoResourceList - variadic helper for `NewResourceSet`.
pub trait IntoResourceList {
    fn into_resource_list(self) -> Vec<Resource>;
}

impl IntoResourceList for Vec<Resource> {
    fn into_resource_list(self) -> Vec<Resource> {
        self
    }
}

impl<const N: usize> IntoResourceList for [Resource; N] {
    fn into_resource_list(self) -> Vec<Resource> {
        self.into_iter().collect()
    }
}

impl IntoResourceList for () {
    fn into_resource_list(self) -> Vec<Resource> {
        Vec::new()
    }
}
