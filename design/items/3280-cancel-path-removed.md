The cancellable look path is removed (#3280; no schema or wire change; 2026-12-25).
It cancelled one bounded store read inside the backend for a front end with a second reader thread, and `klatch acp` (#3263) was the only one. MCP does not need it: the one long call is `klatch_wait`, whose poll loop in `McpServer` is ended by `with_cancel` (the HTTP front end uses it). The stdio MCP server reads its input on the thread that serves, so it does not see `notifications/cancelled` during a wait; acting on it needs a reader thread feeding `with_cancel`, not this path.
The stdio gap is #3307.
