A label too long for its key names is refused when sealed

Sealing refuses a label over 34 characters, so its key name and its rotation name stay within the 64 character key-name limit. This is the smaller change (a check in check_sealable) over raising the limit, which would touch every key backend.
