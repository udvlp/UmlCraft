//! Helpers for the `serde` attributes of the model's types.

/// For `skip_serializing_if`: the value is its type's default.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// For `default`: a flag that is on unless the file says otherwise.
pub(crate) fn yes() -> bool {
    true
}

/// For `skip_serializing_if` with [`yes`]: the flag is on, as it is when left out.
pub(crate) fn is_true(b: &bool) -> bool {
    *b
}
