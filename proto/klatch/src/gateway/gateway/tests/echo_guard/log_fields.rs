//! The structured fields of a log macro (#1920): `tracing::warn!(member = %m, target: "t", "text")` puts its fields, and
//! a target, before the message, so the message is the first string argument, not the first argument.

use super::lex::Tok;
use super::rules::template_index;

/// The macros that log with structured fields.
const LOG_MACROS: &[&str] = &["trace", "debug", "info", "warn", "error"];

/// Whether `m` is a log macro.
pub(super) fn is_log_macro(m: &str) -> bool {
    LOG_MACROS.contains(&m)
}

/// The index of the format string among the arguments of `m`: for a log macro the first string argument (the fields before
/// it are not text), for any other the fixed place `template_index` gives.
pub(super) fn template_at(m: &str, args: &[&[Tok]]) -> usize {
    if is_log_macro(m) {
        args.iter()
            .position(|a| matches!(a.first(), Some(Tok::Str(_))))
            .unwrap_or(0)
    } else {
        template_index(m)
    }
}

/// The value a log field gives: `name = %value` and `name = ?value` give `value`, a bare `%value`, `?value` or identifier
/// is itself, and a `target: ".."` or `parent: span` option has none.
pub(super) fn log_field_value(field: &[Tok]) -> &[Tok] {
    if matches!(field.get(1), Some(Tok::P(':'))) {
        return &[];
    }
    let value = match field.get(1) {
        Some(Tok::P('=')) => &field[2..],
        _ => field,
    };
    value
        .strip_prefix(&[Tok::P('%')])
        .or_else(|| value.strip_prefix(&[Tok::P('?')]))
        .unwrap_or(value)
}
