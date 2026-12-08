The credential scanner reads more formats, and a leading character no longer makes a placeholder (#2351; no schema change; 2026-12-08).
Added shapes: GitLab, more Slack kinds, GitHub `ghr_`, Hugging Face, Google access tokens, Azure `AccountKey=`. Added secret fields: `secret_access_key`, `SecretAccessKey`. Added label: `MYSQL_PWD`. The shapes are also matched on a copy with full-width and similar letter forms read as ASCII, with the scrub floor's table; the label rules read the text as written. `bearer` counts in any case (outside an authorization header, other than `Bearer`, the token needs a digit). `Basic` counts only in an authorization header whose value decodes to a name, a colon and a real password.

Two rules are plain assignments, narrower than a label, so prose does not trip them. `password`, `passwd`, `passphrase` or `secret` may end a longer name only when `=` follows with no space (`PGPASSWORD=X`); `pass` and `pwd` may not (`bypass=`, `PWD=`). A hex value of 32 or more after `token`, `apikey` or `api_key` counts only after `:` or `=`, so "the token <commit hash>" passes.

A value that starts with `$`, `<`, `[`, `{` or `*` is a placeholder only when it goes on as one: a variable or expansion, a bracketed or bare name, a mask, emphasis or a YAML alias. `(`, `.`, `>` and `}` are unchanged: they are what is left when a label sat inside brackets.

Left to the owner: a password that is itself a plain variable name (`$` then letters and digits only) still passes everywhere. Refusing some of those means guessing which names are passwords, at the cost of refusing real variable names.

The work bound of #2350 holds: the one new read that a crafted text could repeat (the name after a `$`) is read once per word.
