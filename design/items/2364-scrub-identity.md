What an open may destroy beside the store

An open destroys a file only when it can be klatch's own leftover. The conversion's second name (`<store>.old`) is the
plaintext database itself, so beside an encrypted store it is overwritten and removed when it is a regular file that
begins as a plain SQLite database, or whose first 512 bytes are zeros (a scrub overwrites from the start, so one that
stopped part way leaves that), and stderr says so. Any other file of that name is left alone. The encrypted copy's name
(`<store>.encrypting`) never holds plaintext, so it is cleared only when a conversion is about to write it, and not
even then when it holds a plain database.

Limit: names and contents are all there is to go on. A plaintext SQLite database that a person puts at `<store>.old`
beside an encrypted store looks like the leftover and is removed (with the notice). Keeping it would mean that a real
leftover stays too. A record of the conversion on disk could tell them apart; none is written.
