- A session's input is bounded. A member that kept sending requests while not reading its answers could grow the
  server's memory without limit (daemon socket, `/v1/ws`, `/v1/stream` with `POST /v1/frames`, `klatch serve --stdio`).
  A session now holds at most 8 MiB of unanswered input and then stops reading, so the data waits in the connection,
  and `POST /v1/frames` answers 429 as it already documented. A client that writes more than that, and reads none of
  its answers meanwhile, is ended as a slow consumer (#2396).
