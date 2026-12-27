use super::*;
use crate::domain::path_echo_fixture::{clean, nasty_gone};

/// #1805: the path of the binary comes from the integrator's configuration (a flag, an environment variable) and
/// may be named in the error; it must not reach a log or a terminal raw.
#[test]
fn a_binary_that_cannot_start_is_named_escaped() {
    let e = Client::connect(&nasty_gone().join("klatch"), &[])
        .err()
        .expect("an error");
    assert!(matches!(e, Error::Session(_)));
    clean(&e.to_string());
}
