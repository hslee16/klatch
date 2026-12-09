The settings diff shows only changes and never an unchanged or changed value outside hooks (#2358; no schema change; 2026-12-09).
The ticket found that the diff printed every line of the settings file, so an `env` token reached the terminal or a log. Smallest design: `settings_diff` prints changed lines plus two lines of context taken only from the `hooks` subtree (all klatch edits); an unchanged line outside `hooks` is never printed; a changed line outside `hooks` shows its key and `(value hidden)`. The context count of two is a default, not a decision; the file diff for other consumers is unchanged.

Behaviour, text and storage changes: the diff printed by init, consent and uninstall is shorter and redacted. No schema migration, no golden or bench change.
