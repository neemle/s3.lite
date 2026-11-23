use crate::domain::policy::condition::func::Function;

/// IntoFunctionList - variadic helper for `NewFunctions`.
pub trait IntoFunctionList {
    fn into_function_list(self) -> Vec<Function>;
}

impl IntoFunctionList for Vec<Function> {
    fn into_function_list(self) -> Vec<Function> {
        self
    }
}

impl<const N: usize> IntoFunctionList for [Function; N] {
    fn into_function_list(self) -> Vec<Function> {
        self.into_iter().collect()
    }
}

impl IntoFunctionList for () {
    fn into_function_list(self) -> Vec<Function> {
        Vec::new()
    }
}
