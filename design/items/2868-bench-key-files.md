---
Part of #2868. The fault scenarios in `klatch-bench` (`scenarios/keys.rs`) counted every file in the keys directory as a key, so the store generation copy that #2875 writes beside the key (extension `gen`) made two scenarios report a leftover key. Their helper now skips that copy; the path-filtered bench job did not run on #2875, so main was red on it until this change.
