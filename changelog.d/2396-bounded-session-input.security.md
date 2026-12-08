- A session's input is bounded. A member that kept sending requests while not reading its answers could grow the
  server's memory without limit (daemon socket, `/v1/ws`, `/v1/stream` with `POST /v1/frames`, `klatch serve --stdio`).
  A busy session now stops reading, so the data waits in the connection, and `POST /v1/frames` answers 429 as it
  already documented. A client that writes a very large batch before reading anything is now ended as a slow consumer
  (#2396).
