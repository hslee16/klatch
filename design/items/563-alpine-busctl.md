A box without `busctl` asks the keyring's lock state through `dbus-send` (#563; no schema change; 2026-12-16).
The design items for #561 and #563 ask the default collection's `Locked` property with `busctl` after a silent miss, and
`SearchItems` with `busctl` after a silent `clear`. `busctl` is part of systemd (or elogind), so Alpine and minimal
containers lack it. Measured in an Alpine 3.25 container (aarch64, musl, gnome-keyring, throwaway secrets) with the
new `alpine` variant of `proto/linux-keys/run.sh`: without a second way to ask, a locked keyring and a missing login
collection give a silent exit 1 from `secret-tool lookup` and `clear`, so without a second way to ask klatch read
"no key" (the real test for a missing collection failed with `Ok(None)`) and, from reading `delete` (not run against
the old code), counted a revoke as done while the item stayed. `secret-tool store` fails in both states, so no key
could be made there.

    **Decision.** When `busctl` cannot be started, the same two questions go to `dbus-send`, which comes with the `dbus`
    package that provides the session bus. A `busctl` that starts and fails, hangs or says something unexpected is not
    second-guessed, so boxes that have it behave as before. `gdbus`, named in the design item for #561, is not used:
    it is not installed by `secret-tool`'s own dependencies.

    **Measured after the change.** On Alpine the two missing and locked collection tests pass (read and revoke both
    refuse), the `join` on an empty bus fails with no key file, and the 9 `linux_keyring` tests pass on an unlocked
    keyring. The Debian `bus` and `locked` variants pass; `locked` now locks the collection with `dbus-send`, so one
    command serves both images.

    **Still open.** With neither program the old behaviour remains (a plain miss, and a revoke that reports success);
    `doctor` does not warn about it. Not run: Alpine on x86_64, KWallet or KeePassXC on Alpine, elogind's `busctl`.
