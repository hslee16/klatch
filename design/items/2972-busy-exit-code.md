A lock timeout exits 5; the other documented exit codes were corrected, not built (#2972; no schema change; 2026-12-16).
A store error that is `Busy`, and a `busy` answer from the daemon over its socket, end a command with exit 5; the
text on standard error is unchanged. The rule is one function, `klatch::exit_code::of`, applied in `main`.

   The places that turned a lock into a plain failure were changed to keep it: the daemon's opening of the store, the
   conversion of a plaintext database and a restore that finds another process holding the store. Section 8.8 also
   listed 2 for a refusal, 3 for a usage error and 4 for "not a member", which were never built. They were not added:
   2 is what blocks a tool call or wakes a session in a harness hook and what the argument parser already uses for a
   usage error, and nothing is known to depend on 3 or 4. The document now says what the binary does. Hooks are not
   changed: they report the failure in their output and exit 0. `klatch-server` has its own exit codes.
