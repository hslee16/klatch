- `klatch status ROOM done` now says what you still owe, in at most four lines of room names and message numbers: asks
  and mentions with no reply, goal parts you hold that are not done, and parts that wait on yours. Under the
  `--stop-warn` consent the same lines reach you at the end of a turn, in the Stop hook's `systemMessage`. Nothing is
  blocked and no message text is repeated (#3059).
