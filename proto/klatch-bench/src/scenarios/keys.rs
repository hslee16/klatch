use super::*;

pub(super) fn all() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_store_is_encrypted_and_a_lost_key_comes_back_from_its_recovery_code",
            origin: "#155, #156, R32, R34",
            layer: "fault",
            run: lost_key,
        },
        Scenario {
            name: "a_backup_is_encrypted_a_restore_brings_it_back_and_a_readable_export_is_audited",
            origin: "#159, R38",
            layer: "fault",
            run: backup_and_export,
        },
        Scenario {
            name: "a_backup_and_its_recovery_code_bring_the_store_back_on_an_empty_machine",
            origin: "#2367",
            layer: "fault",
            run: empty_machine_restore,
        },
        Scenario {
            name: "a_sealed_label_needs_its_own_key_and_the_key_comes_back_from_its_recovery_code",
            origin: "#160, D3, D4",
            layer: "fault",
            run: sealed_label,
        },
        Scenario {
            name: "a_worker_holds_only_what_its_credential_carries_and_loses_it_on_revoke_or_expiry",
            origin: "#121, #120, #161",
            layer: "fault",
            run: workers,
        },
        Scenario {
            name: "a_run_is_its_own_namespace_archived_encrypted_and_removed_without_touching_anything_else",
            origin: "#122, #118",
            layer: "fault",
            run: runs,
        },
        Scenario {
            name: "rotating_the_key_keeps_every_message_and_retires_the_old_key",
            origin: "#155, R34",
            layer: "fault",
            run: rotation,
        },
        Scenario {
            name: "rotating_the_key_moves_the_archives_too_so_archived_messages_still_restore",
            origin: "#628, DESIGN 77",
            layer: "fault",
            run: rotation_with_archive,
        },
    ]
}

/// An archived message must come back after a key rotation (#628): the archive files move to the new key with the
/// store, and `admin archives` finds every file usable.
fn rotation_with_archive(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("alice", &["post", "r", "old message with the code hunter2"])?;
    w.advance(10 * 86_400);
    w.ok("alice", &["post", "r", "recent message"])?;
    check(
        w.admin(&["retention", "r", "7"], "").ok,
        "setting retention failed",
    )?;
    let made = w.admin(&["archive", "--room", "r"], "");
    check(made.ok, format!("archive failed: {}", made.stderr))?;
    let rotated = w.admin(&["rotate-key"], "rotate");
    check(rotated.ok, format!("rotate failed: {}", rotated.stderr))?;
    let listing = w.admin(&["archives"], "");
    check(
        listing.ok,
        format!(
            "an archive is unusable after the rotation: {}{}",
            listing.stdout, listing.stderr
        ),
    )?;
    let files: Vec<_> = std::fs::read_dir(w.home.join("archive"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    check(files.len() == 1, format!("{} archive files", files.len()))?;
    let back = w.admin(&["restore-archive", &files[0].to_string_lossy()], "");
    check(
        back.ok,
        format!("restore failed after rotation: {}", back.stderr),
    )?;
    has(&back.stdout, "restored 1 messages", "wrong restore count")?;
    has(
        &w.admin(&["export", "r"], "r").stdout,
        "hunter2",
        "the archived message did not come back",
    )?;
    Ok(vec![])
}

fn read_all(dir: &std::path::Path) -> Vec<u8> {
    let mut all = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_file() {
                all.extend(std::fs::read(e.path()).unwrap_or_default());
            }
        }
    }
    all
}

fn key_files(w: &World) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(w.home.join("keys"))
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                // the store generation copy (#2868) sits beside the key but is not a key
                .filter(|p| p.extension().is_none_or(|x| x != "gen"))
                .collect()
        })
        .unwrap_or_default()
}

fn lost_key(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("alice", &["post", "vault", "the launch code is hunter2"])?;
    let data = read_all(&w.home);
    check(
        !data.windows(7).any(|x| x == b"hunter2") && !data.windows(5).any(|x| x == b"vault"),
        "the store is readable on disk",
    )?;
    // the code is shown behind the terminal gate and is audited
    let code = w.admin(&["recovery"], "recovery");
    check(code.ok, format!("recovery failed: {}", code.stderr))?;
    let code_line = code
        .stdout
        .lines()
        .find(|l| l.starts_with("KLATCH-"))
        .ok_or("no recovery code printed")?
        .to_string();
    has(
        &w.admin(&["audit"], "").stdout,
        "recovery-show",
        "the audit does not show the code was read",
    )?;
    // lose the key: the store is refused, loudly, and no new key is made
    for k in key_files(w) {
        std::fs::remove_file(k).map_err(|e| e.to_string())?;
    }
    has(
        &w.refused("alice", &["read", "vault"])?,
        "klatch admin recover",
        "a lost key was not refused with the way back",
    )?;
    check(
        key_files(w).is_empty(),
        "a new key was made over an existing store",
    )?;
    // a wrong code is refused and changes nothing; the right one restores the key
    let wrong = w.admin_keyless_typing(&["recover"], &["KLATCH-AAAA-AAAA", "recover"]);
    check(!wrong.ok, "a wrong code was accepted")?;
    check(key_files(w).is_empty(), "a wrong code put a key in place")?;
    let right = w.admin_keyless_typing(&["recover"], &[&code_line, "recover"]);
    check(right.ok, format!("recover failed: {}", right.stderr))?;
    has(
        &w.ok("bob", &["read", "vault"])?,
        "hunter2",
        "the data did not come back",
    )?;
    Ok(vec![])
}

/// The new or wiped machine (#2367): only a backup file and the recovery code are left. `restore` takes the code only
/// if it opens the backup, with the failure limit, and puts the store and the key back together.
fn empty_machine_restore(w: &World) -> Res {
    w.set_clock(T0);
    w.ok("alice", &["post", "vault", "the launch code is hunter2"])?;
    let code = w.admin(&["recovery"], "recovery");
    check(code.ok, format!("recovery failed: {}", code.stderr))?;
    let code_line = code
        .stdout
        .lines()
        .find(|l| l.starts_with("KLATCH-"))
        .ok_or("no recovery code printed")?
        .to_string();
    let file = w.home.join("carried.db");
    let file_s = file.to_string_lossy().into_owned();
    let made = w.admin(&["backup", &file_s], "");
    check(made.ok, format!("backup failed: {}", made.stderr))?;
    // wipe the machine: no store, no logs, no key
    for entry in std::fs::read_dir(&w.home)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        if entry.file_name().to_string_lossy().starts_with("rooms.db") {
            std::fs::remove_file(entry.path()).map_err(|e| e.to_string())?;
        }
    }
    for k in key_files(w) {
        std::fs::remove_file(k).map_err(|e| e.to_string())?;
    }
    // a wrong code is refused, counted, and changes nothing
    let wrong = w.admin_keyless_typing(&["restore", &file_s], &["KLATCH-AAAA-AAAA", "restore"]);
    check(!wrong.ok, "a wrong code restored a backup")?;
    check(!w.has_store(), "a wrong code made a store")?;
    check(key_files(w).is_empty(), "a wrong code put a key in place")?;
    has(&wrong.stderr, "wrong", "a wrong code was not called wrong")?;
    let started = Instant::now();
    let right = w.admin_keyless_typing(&["restore", &file_s], &[&code_line, "restore"]);
    let restore_ms = ms(started);
    check(right.ok, format!("restore failed: {}", right.stderr))?;
    check(w.has_store(), "no store came back")?;
    check(
        key_files(w).len() == 1,
        "the key did not come back with the store",
    )?;
    has(
        &w.ok("bob", &["read", "vault"])?,
        "hunter2",
        "the data did not come back",
    )?;
    check(key_files(w).len() == 1, "a command made another key")?;
    Ok(vec![("empty_machine_restore_ms".into(), restore_ms)])
}

fn rotation(w: &World) -> Res {
    w.set_clock(T0);
    for i in 0..40 {
        w.ok("alice", &["post", "r", &format!("message number {i}")])?;
    }
    let old_key = std::fs::read(&key_files(w)[0]).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let rotated = w.admin(&["rotate-key"], "rotate");
    let rotate_ms = ms(started);
    check(rotated.ok, format!("rotate failed: {}", rotated.stderr))?;
    has(
        &rotated.stdout,
        "New recovery code: KLATCH-",
        "no new recovery code",
    )?;
    let new_key = std::fs::read(&key_files(w)[0]).map_err(|e| e.to_string())?;
    check(old_key != new_key, "the key did not change")?;
    check(key_files(w).len() == 1, "a temporary key file was left")?;
    let read = w.ok("bob", &["read", "r"])?;
    check(
        read.lines().count() == 40,
        format!("{} of 40 messages after rotation", read.lines().count()),
    )?;
    // the old key no longer opens the store
    std::fs::write(&key_files(w)[0], &old_key).map_err(|e| e.to_string())?;
    check(
        !w.run("carol", &["read", "r"]).ok,
        "the old key still opens the store",
    )?;
    // put the new key back so the end-of-scenario store check can open the rotated store
    std::fs::write(&key_files(w)[0], &new_key).map_err(|e| e.to_string())?;
    Ok(vec![("rotate_ms".into(), rotate_ms)])
}

fn backup_and_export(w: &World) -> Res {
    w.set_clock(T0);
    w.ok(
        "alice",
        &["post", "r", "kept in the backup: the code is hunter2"],
    )?;
    let file = w.home.join("archive.db");
    let file_s = file.to_string_lossy().into_owned();
    let started = Instant::now();
    let made = w.admin(&["backup", &file_s], "");
    let backup_ms = ms(started);
    check(made.ok, format!("backup failed: {}", made.stderr))?;
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    check(
        !bytes.windows(7).any(|x| x == b"hunter2"),
        "the backup holds plaintext",
    )?;
    check(
        !w.admin(&["backup", &file_s], "").ok,
        "a backup overwrote a file",
    )?;
    w.ok("alice", &["post", "r", "posted after the backup"])?;
    let started = Instant::now();
    let restored = w.admin(&["restore", &file_s], "restore");
    let restore_ms = ms(started);
    check(restored.ok, format!("restore failed: {}", restored.stderr))?;
    let read = w.ok("bob", &["read", "r", "--peek"])?;
    has(
        &read,
        "hunter2",
        "the backed up message is gone after a restore",
    )?;
    lacks(
        &read,
        "posted after the backup",
        "the restore kept a later message",
    )?;
    check(
        w.home.join("rooms.db.before-restore").exists(),
        "the replaced store was not kept",
    )?;
    // the readable export is the one deliberate way out, and it leaves a record
    let started = Instant::now();
    let export = w.admin(&["export", "r"], "r");
    let export_ms = ms(started);
    check(export.ok, format!("export failed: {}", export.stderr))?;
    has(&export.stdout, "hunter2", "the export is not readable")?;
    has(
        &w.admin(&["audit"], "").stdout,
        "export",
        "the export is not in the audit",
    )?;
    check(
        !w.admin(&["export", "r"], "wrong").ok,
        "an export ran without the room typed back",
    )?;
    Ok(vec![
        ("backup_ms".into(), backup_ms),
        ("restore_ms".into(), restore_ms),
        ("export_ms".into(), export_ms),
    ])
}

/// Clears alice and carol, seals the label `private` on the room `vault`, and checks a member with the key can use it.
fn protect_private_label(w: &World) -> Result<(), String> {
    for who in ["alice", "carol"] {
        check(w.admin(&["clear", who, "private"], "").ok, "clear failed")?;
    }
    check(
        w.admin(&["label", "vault", "private"], "").ok,
        "label failed",
    )?;
    let sealed = w.admin(&["seal-label", "private"], "");
    check(sealed.ok, format!("seal-label failed: {}", sealed.stderr))?;
    has(&sealed.stdout, "a key was made", "no label key was made")?;
    check(
        !w.admin(&["seal-label", "public"], "").ok,
        "the lowest label was sealed",
    )?;
    // a member cleared for the label holds its key and reads and writes normally
    w.ok(
        "alice",
        &["post", "vault", "the sealed launch code is hunter2"],
    )?;
    has(
        &w.ok("carol", &["read", "vault", "--peek"])?,
        "hunter2",
        "a member with the key could not read",
    )
}

/// The recovery code that `admin recovery` prints for the label key.
fn label_recovery_code(w: &World) -> Result<String, String> {
    let codes = w.admin(&["recovery"], "recovery");
    let code = codes
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("label private: "))
        .ok_or("no recovery code for the label key")?;
    Ok(code.trim().to_string())
}

fn sealed_label(w: &World) -> Res {
    w.set_clock(T0);
    protect_private_label(w)?;
    // the label key is the only way in: the store key alone shows neither the text nor lets text be written
    let label_code = label_recovery_code(w)?;
    let keyfile = key_files(w)
        .into_iter()
        .find(|p| p.to_string_lossy().contains(".label.private"))
        .ok_or("no label key file")?;
    let saved = std::fs::read(&keyfile).map_err(|e| e.to_string())?;
    std::fs::remove_file(&keyfile).map_err(|e| e.to_string())?;
    let blind_run = w.run("carol", &["read", "vault", "--peek"]);
    let blind = format!(
        "ok={} {}{}",
        blind_run.ok, blind_run.stdout, blind_run.stderr
    );
    lacks(
        &blind,
        "hunter2",
        "the text was readable without the label key",
    )?;
    has(&blind, "sealed", "no note that the message is sealed")?;
    has(
        &w.refused(
            "alice",
            &["post", "vault", "plain text under a sealed label"],
        )?,
        "sealed and you hold no key",
        "a write without the label key was not refused",
    )?;
    // the key comes back from its recovery code, and a code for another key does not
    check(
        !w.admin_typing(
            &["recover", "--label", "private"],
            &["recover", "KLATCH-AAAA-AAAA"],
        )
        .ok,
        "a wrong code was accepted",
    )?;
    // a well formed code that opens nothing of the label (here the store's own) is not taken (#2368)
    let store_code = w
        .admin(&["recovery"], "recovery")
        .stdout
        .lines()
        .find(|l| l.starts_with("KLATCH-"))
        .ok_or("no recovery code printed")?
        .trim()
        .to_string();
    check(
        !w.admin_typing(
            &["recover", "--label", "private"],
            &["recover", &store_code],
        )
        .ok && !keyfile.exists(),
        "the store's code was taken for a label",
    )?;
    let back = w.admin_typing(
        &["recover", "--label", "private"],
        &["recover", &label_code],
    );
    check(back.ok, format!("recover failed: {}", back.stderr))?;
    check(
        std::fs::read(&keyfile).map_err(|e| e.to_string())? == saved,
        "the restored key differs",
    )?;
    has(
        &w.ok("carol", &["read", "vault", "--peek"])?,
        "hunter2",
        "the text did not come back",
    )?;
    // the person administering holds every label key, and the readable export is audited
    has(
        &w.admin(&["export", "vault"], "vault").stdout,
        "hunter2",
        "the export cannot read a sealed label",
    )?;
    Ok(vec![])
}

/// Issues a keyless credential bundle for `member` with the given clearance and ttl, parented to `lead`.
fn issue_bundle(
    w: &World,
    member: &str,
    clearance: &str,
    ttl: &str,
) -> (crate::world::Run, std::path::PathBuf) {
    let out = w.home.join(format!("{member}.bundle"));
    let o = w.run(
        "launcher",
        &[
            "worker",
            "issue",
            member,
            "--clearance",
            clearance,
            "--ttl",
            ttl,
            "--parent",
            "lead",
            "--out",
            &out.to_string_lossy(),
            "--keyless",
        ],
    );
    (o, out)
}

fn workers(w: &World) -> Res {
    w.set_clock(T0);
    check(
        w.admin(&["label", "vault", "private"], "").ok,
        "label failed",
    )?;
    check(
        w.admin(&["seal-label", "private"], "").ok,
        "seal-label failed",
    )?;
    let (hi, hi_path) = issue_bundle(w, "w-hi", "private", "600");
    check(hi.ok, format!("issue failed: {}", hi.stderr))?;
    let (lo, lo_path) = issue_bundle(w, "w-lo", "internal", "600");
    check(lo.ok, format!("issue failed: {}", lo.stderr))?;
    // neither bundle holds a key: the workers reach the store through the world's daemon (#2853)
    w.start_daemon()?;
    check_worker_posts_and_export(w, &hi_path, &lo_path)?;
    check_audit_names_parent_not_token(w)?;
    check_revocation_and_expiry(w, &hi_path)?;
    Ok(vec![])
}

/// The cleared worker writes under the sealed label, the low one is refused, and the export names a verified sender.
fn check_worker_posts_and_export(
    w: &World,
    hi_path: &std::path::Path,
    lo_path: &std::path::Path,
) -> Result<(), String> {
    // the worker with the clearance writes under the sealed label, verified, with no
    // keystore and no typed name
    let post = w.as_worker(
        hi_path,
        &["post", "vault", "the sealed launch code is hunter2"],
    );
    check(
        post.ok,
        format!("the cleared worker could not post: {}", post.stderr),
    )?;
    let own = w.as_worker(hi_path, &["read", "vault", "--peek"]);
    check(own.ok, format!("read failed: {}", own.stderr))?;
    // below the room's label the other worker is refused, whatever it holds
    has(
        &w.as_worker(lo_path, &["read", "vault"]).stderr,
        "above your clearance",
        "a worker below the room was not refused",
    )?;
    // the credential is the only identity: a typed name cannot be added to it
    let mut c = w.as_worker(lo_path, &["post", "r", "x"]);
    check(c.ok, "the lower worker could not post in an open room")?;
    c = w.admin(&["export", "vault"], "vault");
    has(&c.stdout, "w-hi [", "no verified sender in the export")
        .or_else(|_| has(&c.stdout, "w-hi ", "no verified sender in the export"))?;
    lacks(
        &c.stdout,
        "w-hi (unverified)",
        "a credential holder was marked unverified",
    )?;
    has(
        &c.stdout,
        "hunter2",
        "the export cannot read what the worker sealed",
    )
}

/// The audit names the parent and never the token.
fn check_audit_names_parent_not_token(w: &World) -> Result<(), String> {
    let audit = w.admin(&["audit"], "");
    has(
        &audit.stdout,
        "issue-credential",
        "the issue is not in the audit",
    )?;
    has(
        &audit.stdout,
        "parent=lead",
        "the audit does not name the parent",
    )?;
    lacks(&audit.stdout, "KLATCH-CRED-", "a token reached the audit")
}

/// Revocation and expiry stop a worker at once.
fn check_revocation_and_expiry(w: &World, hi_path: &std::path::Path) -> Result<(), String> {
    check(
        w.run("launcher", &["worker", "revoke", "w-hi"]).ok,
        "revoke failed",
    )?;
    has(
        &w.as_worker(hi_path, &["post", "vault", "after revoke"])
            .stderr,
        "revoked",
        "a revoked worker still posted",
    )?;
    let (short, short_path) = issue_bundle(w, "w-short", "internal", "5");
    check(short.ok, "short issue failed")?;
    check(
        w.as_worker(&short_path, &["post", "r", "in time"]).ok,
        "a fresh credential failed",
    )?;
    w.advance(10);
    has(
        &w.as_worker(&short_path, &["post", "r", "too late"]).stderr,
        "expired",
        "an expired worker still posted",
    )
}

fn runs(w: &World) -> Res {
    w.set_clock(T0);
    for id in ["a", "b"] {
        check(w.launcher(&["run", "create", id]).ok, "run create failed")?;
    }
    w.ok(
        "alice",
        &["post", "run.a.main", "the run a secret is hunter2"],
    )?;
    w.ok("alice", &["post", "run.a.review", "second room of run a"])?;
    w.ok("bob", &["post", "run.b.main", "work for run b"])?;
    w.ok("bob", &["post", "lobby", "an ordinary room"])?;
    let archive = w.home.join("run-a.archive");
    let archive_s = archive.to_string_lossy().into_owned();
    let ended = w.launcher(&["run", "end", "a", "--archive", &archive_s]);
    check(ended.ok, format!("run end failed: {}", ended.stderr))?;
    has(
        &ended.stdout,
        "2 room(s)",
        "the run did not say what it removed",
    )?;
    // the rooms are gone and cannot come back; everything else stays
    has(
        &w.refused("alice", &["post", "run.a.main", "late"])?,
        "not open",
        "a worker recreated a torn-down run",
    )?;
    has(
        &w.ok("carol", &["read", "run.b.main", "--peek"])?,
        "work for run b",
        "another run was touched",
    )?;
    has(
        &w.ok("carol", &["read", "lobby", "--peek"])?,
        "ordinary room",
        "an ordinary room was touched",
    )?;
    // the archive is encrypted and still readable by the person at the terminal, audited
    let bytes = std::fs::read(&archive).map_err(|e| e.to_string())?;
    check(
        !bytes.windows(7).any(|x| x == b"hunter2"),
        "the archive holds plaintext",
    )?;
    let shown = w.admin(&["run-archive", &archive_s, "--run", "a"], "a");
    check(shown.ok, format!("run-archive failed: {}", shown.stderr))?;
    has(
        &shown.stdout,
        "hunter2",
        "the archive did not hold what the run held",
    )?;
    has(
        &shown.stdout,
        "run.a.review",
        "the second room is missing from the archive",
    )?;
    has(
        &w.admin(&["audit"], "").stdout,
        "run-archive",
        "reading the archive is not in the audit",
    )?;
    check(
        !w.admin(&["run-archive", &archive_s, "--run", "b"], "b").ok,
        "an archive opened for another run",
    )?;
    Ok(vec![])
}
