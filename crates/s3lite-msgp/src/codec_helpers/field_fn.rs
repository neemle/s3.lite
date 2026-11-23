use anyhow::Result;

// ---- messages decoded field by field ----

/// Decoder of one field of a message of type `T`: reads the field value into `target` and returns the rest.
pub(crate) type FieldFn<T> = for<'a> fn(&mut T, &'a [u8]) -> Result<&'a [u8]>;
