Ask snippet files must be regular files
`read_snippet` stats the path before opening it and requires a regular file (as `summary --with-main` does), then checks the opened handle again. A fifo with no writer would otherwise wait forever in `open`. Symlinks to regular files are followed (stat, not lstat); whether to refuse symlinks is a policy question left open and filed as a follow-up.
