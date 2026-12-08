A URL password that is only a reference is not read by the label rules (#2514; no schema change; 2026-12-08).
The URL rule already passed `${DB_PASSWORD:-}`, `$DB_PASSWORD!` and `$config['password']`, but the label rules then matched the word inside the reference and read `-}@host`, `!@host` or `]@host` as its value. Such a reference is now taken out of the text the two label rules see. The URL rule and the shape rules read the text as written.

Only these whole forms in `user:REFERENCE@host` are taken out: `${NAME}` with an optional `:` and one of `-=?+` and nothing after it; `$NAME` in upper case followed by one to three of `!?*#%=`, the marks a placeholder may already end in; `$name` followed by subscripts whose keys are letters, digits and `_`. A default or message with text, anything else before the `@`, something that is not a host after it, or a second `@` in the word leaves the text as it was. A mixed or lower case `$name` with marks stays refused, so the open question of #2351 is not decided here.

What this gives up: a password that is literally one of those forms, with a label word in it, is accepted in a URL, as `$NAME!` already is after a label.

The work bound of #2350 holds: what is read after one `://` ends before the next, and the search for a second `@` stops at the `@` of the next URL.
