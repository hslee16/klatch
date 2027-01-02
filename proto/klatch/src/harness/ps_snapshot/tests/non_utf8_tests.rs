//! #3516: one program with a byte that is not UTF-8 in its name or arguments does not blank the whole process table.

use super::*;

#[test]
fn a_byte_that_is_not_utf8_in_another_process_leaves_the_table_readable() {
    let d = dir("non-utf8");
    let body = format!(
        "printf '%s\\n' '{TABLE}'\nprintf '  999     1 Fri Nov  6 03:04:05 2026 odd\\377name\\n'\n"
    );
    let ps = fake_ps(&d, &body);
    assert!(matches!(ps.lookup(10), Lookup::Found(i) if i.command == "claude"));
    assert!(matches!(ps.lookup(999), Lookup::Found(i) if i.command == "odd\u{fffd}name"));
}
