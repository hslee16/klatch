Settings files changed during a prompt are not overwritten (#2387; no schema change; 2026-12-09).
The plan keeps the settings value it read. Just before the atomic write (and before the delete of an emptied file in `init --uninstall`) the file is read again and compared with that value; if it differs, or appeared or went, the command refuses and writes nothing.

Smallest design: refuse, do not re-merge and ask again; the human runs the command again, which shows a fresh diff. The comparison is on the parsed JSON, so a formatting-only change does not refuse. The window between the re-read and the rename is not closed (no lock). With `--scope both`, files written before the changed one stay written. The Codex hooks file goes through the same check. Follow-up ticket for the re-merge option.
