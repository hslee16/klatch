//! #1809: `admin archive`, `admin archives`, `admin backup`, `admin restore` and `admin restore-archive` name a file
//! or directory from the `--file` flag or the store path in their lines, and keep the `--file` text in the audit. Each
//! one is escaped. Every test drives the real builder (or the real command) with a path holding an escape sequence, a
//! bidi override and a zero width character.

use super::command_tests::{Env, this_test};
use super::route::{ArchiveAct, KeyAct, Keystore};
use super::{archive, keys};
use crate::path_echo_fixture::{Scratch, clean, nasty_gone};
use klatch::store::areas::*;
use klatch::store::{ArchiveInfo, ArchiveState};

#[test]
fn the_restored_and_archived_lines_escape_the_file() {
    clean(&archive::restored_line(3, &nasty_gone()));
    clean(&archive::archived_line("lobby", 3, &nasty_gone()));
}

#[test]
fn the_no_archives_and_key_missing_lines_escape_the_directory() {
    clean(&archive::no_archives_line(&nasty_gone()));
    clean(&archive::key_missing_line(&nasty_gone()));
}

#[test]
fn every_archive_listing_line_escapes_the_file() {
    let info = |state| ArchiveInfo {
        path: nasty_gone().join("a.db"),
        bytes: 1,
        modified: None,
        state,
    };
    let ok = ArchiveState::Ok {
        rooms: vec!["lobby".into()],
        messages: 1,
        oldest: 0,
        newest: 0,
    };
    let mut totals = archive::Totals::default();
    for state in [
        ok,
        ArchiveState::Unreadable("bad pages".into()),
        ArchiveState::Partial,
    ] {
        // the tabs between the columns are the listing's own
        clean(&archive::archive_line(&info(state), 0, &mut totals).replace('\t', " "));
    }
}

/// The audit rows of `action` as the store keeps them: the `--file` text is stored escaped, so the listing, which
/// flattens only control characters, cannot show a bidi override or a zero width character.
fn kept(e: &Env, action: &str) -> String {
    let row = e
        .store()
        .audit_log(100)
        .unwrap()
        .into_iter()
        .find(|r| r.action == action)
        .expect("an audit row");
    format!("{} {}", row.target, row.detail)
}

fn key_act(e: &Env, act: KeyAct) {
    keys::key_command(
        &e.db(),
        &super::prove::proof_for_tests(),
        Keystore::Key(act),
    )
    .unwrap();
}

#[test]
fn the_audit_keeps_the_backup_file_escaped() {
    let Some(e) = Env::begin(this_test!(), "audit-backup") else {
        return;
    };
    e.old_messages("lobby", 1);
    let s = Scratch::new("audit-backup");
    key_act(
        &e,
        KeyAct::Backup {
            file: s.nasty().join("b.db"),
        },
    );
    clean(&kept(&e, "backup"));
}

#[test]
fn the_audit_keeps_the_restore_file_escaped() {
    let Some(e) = Env::begin(this_test!(), "audit-restore") else {
        return;
    };
    e.old_messages("lobby", 1);
    let s = Scratch::new("audit-restore");
    let file = s.nasty().join("b.db");
    key_act(&e, KeyAct::Backup { file: file.clone() });
    key_act(&e, KeyAct::Restore { file });
    clean(&kept(&e, "restore"));
}

#[test]
fn the_audit_keeps_the_restored_archive_file_escaped() {
    let Some(e) = Env::begin(this_test!(), "audit-restore-archive") else {
        return;
    };
    e.old_messages("lobby", 2);
    for act in [
        ArchiveAct::Retention {
            room: "lobby".into(),
            days: "1".into(),
        },
        ArchiveAct::Archive {
            room: Some("lobby".into()),
            all_rooms: false,
        },
    ] {
        keys::key_command(
            &e.db(),
            &super::prove::proof_for_tests(),
            Keystore::Archive(act),
        )
        .unwrap();
    }
    let s = Scratch::new("audit-restore-archive");
    let made = std::fs::read_dir(e.archive_dir())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let file = s.nasty().join("a.db");
    std::fs::copy(made.path(), &file).unwrap();
    keys::key_command(
        &e.db(),
        &super::prove::proof_for_tests(),
        Keystore::Archive(ArchiveAct::RestoreArchive { file }),
    )
    .unwrap();
    clean(&kept(&e, "restore-archive"));
}
