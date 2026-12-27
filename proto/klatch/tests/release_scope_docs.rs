//! The README, SECURITY.md, UNINSTALL.md and DESIGN.md say what the first release is (#1237, #1238, epic #1232): a public
//! local-only pre-release, not a 1.0, not for sensitive data, with klatch-server as a second binary. They must not keep
//! sentences from the time before the daemon and the loopback listeners existed, and the scope, wire, platform and
//! known-limit statements are pinned so a later edit cannot drop one quietly.

use std::path::Path;

/// The file with every run of whitespace collapsed to one space, so a pinned phrase may wrap across lines.
fn read(rel: &str) -> String {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
    .unwrap_or_else(|e| panic!("{rel}: {e}"));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What one document must and must not say. `any_case` and `never` ignore case.
struct Doc {
    name: &'static str,
    any_case: &'static [&'static str],
    exact: &'static [&'static str],
    never: &'static [&'static str],
    never_exact: &'static [&'static str],
}

/// The "on macOS" key sentence is from #480; "no unmarked release" is the gate wording of 2026-11-14 (#419).
const DOCS: &[Doc] = &[
    Doc {
        name: "README.md",
        any_case: &[
            "local-only pre-release",
            "not a 1.0",
            "sensitive data",
            "outside security review",
        ],
        exact: &[
            "Remote transports are not part of this release",
            "stdio, a Unix socket",
            "none of these is encrypted",
            "none leaves the machine",
            "a non-loopback listener refuses to start",
            "clients/recipes/behind-a-tunnel.md",
            "never forward or proxy the port",
            "manual Platform tests workflow",
            "on macOS the key is in a file readable only by you",
            "macOS arm64",
            "Linux x86_64",
            "Linux aarch64",
            "macOS x86_64",
            "Windows",
            "unsupported",
            "Out of scope",
            "Known limits",
            "xattr -d com.apple.quarantine",
            "Unattributed",
            "#563",
            "#561",
            "#1027",
            "newest release only",
            "Optional tools",
            "proto/scripts/team",
        ],
        never: &[
            "no daemon",
            "no network transport",
            "opens no socket",
            "nothing to encrypt yet",
            "not yet released",
            "nothing built",
            "nothing is built",
            "no network transport exists yet",
        ],
        never_exact: &["built and smoke tested"],
    },
    Doc {
        name: "SECURITY.md",
        any_case: &[
            "local-only pre-release",
            "not a 1.0",
            "sensitive data",
            "outside security review",
        ],
        exact: &[
            "Remote transports are not part of this release",
            "stdio, a Unix socket",
            "none of these is encrypted",
            "none leaves the machine",
            "a non-loopback listener refuses to start",
            "clients/recipes/behind-a-tunnel.md",
            "never forward or proxy the port",
            "manual Platform tests workflow",
            "on macOS the key is in a file readable only by you",
            "`klatch-server`",
            "loopback listeners only",
            "proto/klatch-server/tests/no_network.rs",
            "proto/klatch/tests/no_telemetry.rs",
        ],
        never: &[
            "no daemon",
            "no network transport",
            "opens no socket",
            "nothing to encrypt yet",
            "not yet released",
            "nothing built",
            "nothing is built",
            "no network transport exists yet",
        ],
        never_exact: &["built and smoke tested"],
    },
    Doc {
        name: "UNINSTALL.md",
        any_case: &[],
        exact: &[
            "klatch-server",
            "--socket",
            "SIGTERM",
            "klatch-server daemon",
            "security delete-generic-password",
        ],
        never: &[
            "no daemon",
            "no network transport",
            "opens no socket",
            "nothing to encrypt yet",
            "not yet released",
            "nothing built",
            "nothing is built",
            "no network transport exists yet",
        ],
        never_exact: &[],
    },
    Doc {
        name: "INTEGRATION.md",
        any_case: &["klatch-server"],
        exact: &[],
        never: &["there is no daemon and no network transport"],
        never_exact: &[],
    },
    Doc {
        name: "DESIGN.md",
        any_case: &["no unmarked release"],
        exact: &[],
        never: &[
            "nothing is built",
            "stores plaintext",
            "stores and transmits plaintext",
            "transmits plaintext",
            "no public release",
            "the release does not happen until",
        ],
        never_exact: &[],
    },
];

#[test]
fn the_release_documents_say_what_ships_and_nothing_from_before_the_daemon() {
    let mut bad = Vec::new();
    for d in DOCS {
        // "On macOS" at the start of a sentence counts as "on macOS"
        let text = read(d.name).replace("On macOS", "on macOS");
        let low = text.to_lowercase();
        let name = d.name;
        for p in d
            .any_case
            .iter()
            .filter(|p| !low.contains(&p.to_lowercase()))
        {
            bad.push(format!("{name} lacks '{p}'"));
        }
        for p in d.exact.iter().filter(|p| !text.contains(**p)) {
            bad.push(format!("{name} lacks '{p}'"));
        }
        for p in d.never.iter().filter(|p| low.contains(**p)) {
            bad.push(format!(
                "{name} still says '{p}', which is not true of what ships"
            ));
        }
        for p in d.never_exact.iter().filter(|p| text.contains(**p)) {
            bad.push(format!("{name} still says '{p}'"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
