On macOS a hidden prompt edits the typed line itself instead of reading in canonical mode (#2593; no schema change; 2026-12-08).
macOS keeps at most 1024 bytes of a line in canonical mode, newline included. Once full, the terminal drops Enter, Ctrl-C and Ctrl-D, so the read never returned and the over-long refusal could not be reached. Canonical mode gives the reader no sign of a full line, so there is nothing to detect and react to.

So on macOS the hidden read turns `ICANON` off and `proof/tty/line_edit.rs` applies the editing keys of the person's own terminal settings (erase, kill, word erase, literal next, end of input, the end-of-line keys, the carriage return translations, `IUTF8`, `ALTWERASE`). A test compares it with the kernel's canonical mode on a pseudo-terminal over generated key sequences, so what is accepted stays the same. It holds up to 4096 bytes of a line, as Linux does, in a buffer allocated once and wiped. Echo and signal keys stay off, and the saved settings are restored on return, on error and on a caught signal as before.

Linux is unchanged: its canonical mode holds 4095 bytes and still takes the end of the line. The echoed confirmation prompt still reads in canonical mode (#2599): signal keys work there and nothing in it is secret.

As before (item for #1278), SIGKILL during a prompt leaves the terminal as the prompt set it, which now includes line editing off; `stty sane` fixes it.
