A `pr:` or `merged:` post the board will not track gets a hint (#3023; no schema or wire change; 2026-12-17).
The board reads only `pr: #N <title>` and `merged: #N`, and a near miss failed silently. A post that starts with the
exact prefix `pr:` or `merged:` and has no number where the board parser (`number_of`) reads one now gets one line with
the expected form. The post succeeds unchanged and what the board tracks is unchanged. `klatch post` and the keyless
gateway client print the line on standard error; the MCP `klatch_post` result carries it as `hint`. A line the parser
accepts gets nothing, so `merged: #1 #2`, which tracks only the first number, is not hinted.
