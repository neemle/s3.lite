/// Declares one context struct of the AppState.
///
/// ```
/// use s3lite_state::{state_struct, Svc};
/// use std::sync::atomic::AtomicBool;
///
/// state_struct! {
///     /// Example context.
///     pub struct Demo {
///         /// Is the server distributed?
///         pub is_dist: AtomicBool = AtomicBool::new(false);
///         pub iam: Svc<String> = Svc::new();
///     }
/// }
/// static DEMO: Demo = Demo::new();
/// assert!(DEMO.iam.is_none());
/// ```
///
/// Every field is `name: Type = initial value;`; `new()` is a `const fn` (so a context can sit in a `static`) and
/// `Default` is the same value, which makes a fresh, independent state for a test one call away.
#[macro_export]
macro_rules! state_struct {
    ($(#[$smeta:meta])* $svis:vis struct $name:ident { $($(#[$fmeta:meta])* $fvis:vis $field:ident : $ty:ty = $init:expr_2021 ;)* }) => {
        $(#[$smeta])*
        $svis struct $name {
            $($(#[$fmeta])* $fvis $field: $ty,)*
        }

        impl $name {
            /// Every field at the initial value of the static it replaced.
            pub const fn new() -> Self {
                Self { $($field: $init,)* }
            }
        }

        impl ::core::default::Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}
