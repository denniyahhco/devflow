## CONFIRMED

1. **Root test guard panics when `TMPDIR` is not traversable by `nobody`** — [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9153-L9169) and [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9193-L9226)
   - **Failing scenario:** Run `a_capture_path_that_is_not_a_file_is_not_read` as Linux `root` (`euid == 0`, with `CAP_DAC_OVERRIDE`, `CAP_SETUID`, `CAP_CHOWN`) when `TMPDIR` (or any ancestor above `dir.path()`) is `0o700` owned by `0:0` (e.g., `TMPDIR=/root/tmp` or a private root session tmpdir). `std::fs::read(&capture).is_ok()` (line 9153) succeeds as root, so `FsuidNobody::engage(&[root, capture.parent().unwrap(), &capture])` probes `setfsuid`, chowns only those three paths to `65534:65534`, switches `fsuid` to `65534`, and returns `Some(Self)`. Line 9158 then sees `std::fs::read(&capture).is_err() == true` (`EACCES` on the `TMPDIR` ancestor, not on `capture`), enters `if unreadable`, and line 9169 (`std::fs::write(&marker, b"").unwrap()`) panics with `PermissionDenied` because `nobody` cannot traverse `TMPDIR` to reach `.devflow/`.
   - **Fix shape:** Inside `FsuidNobody::engage`, after `setfsuid(NOBODY)`, verify that `capture.parent()` (the directory where `marker` will be written) is reachable as `nobody` (e.g., `std::fs::metadata(dir).is_ok()`, or probing `access`/`open` on it) and that `capture` is actually unreadable (`EACCES` on `capture` while its parent is readable). If the parent is not reachable, restore `setfsuid(0)`, chown every entry of `owned` back to `Some(0), Some(0)`, and return `None` so `root_unguarded` skips cleanly instead of panicking.

2. **`spawn_with_timeout`'s doc comment is misattached to `ProbeLeftLiveGroupMember`** — [opencode.rs](file://crates/devflow-core/src/agents/opencode.rs#L362-L394)
   - **Failing scenario:** Item 13 inserted `struct ProbeLeftLiveGroupMember` and its `Display`/`Error` impls (lines 380-392) between `spawn_with_timeout`'s 18-line doc comment (lines 362-379, starting `/// Run \`cmd\` to completion...`) and `pub(super) fn spawn_with_timeout` (line 394). `rustdoc` now renders `spawn_with_timeout`'s entire contract on `ProbeLeftLiveGroupMember` and leaves `spawn_with_timeout` undocumented.
   - **Fix shape:** Move `ProbeLeftLiveGroupMember` and its trait impls above line 362 so lines 362-379 stay attached to `fn spawn_with_timeout`.

## SUSPECTED

None.

## RESIDUAL RISKS

1. **`FsuidNobody::drop` does not return ownership of `owned` to `0:0`** — [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9153-L9157) and [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9230-L9235)
   - Round 11 added ownership rollback on partial `chown` failure (lines 9217-9219) and triggers `engage` whenever `std::fs::read(&capture).is_ok()`. Under a Linux root with `CAP_DAC_READ_SEARCH + CAP_SETUID + CAP_CHOWN` but without `CAP_DAC_OVERRIDE` or `CAP_FOWNER`, `std::fs::read(&capture)` succeeds via `CAP_DAC_READ_SEARCH`, `engage` hands `root` (`0o700`), `.devflow`, and `capture` to `65534:65534`, the test passes, `Drop` restores only `setfsuid(0)`, and `TempDir::drop` then fails `unlink`/`rmdir` inside the `nobody`-owned directories (silently ignored by `tempfile`), leaking the temp tree. Storing `owned: Vec<PathBuf>` in `FsuidNobody` and chowning back after `setfsuid(0)` in `Drop` closes this symmetrically with the partial-chown rollback.

2. **`unreadable || root_unguarded` assertion under `SECBIT_NO_SETUID_FIXUP` or non-root ambient `CAP_DAC_OVERRIDE`/`CAP_DAC_READ_SEARCH`** — [agent_result.rs](file://crates/devflow-core/src/agent_result.rs#L9153-L9166)
   - If `euid == 0` with `SECBIT_NO_SETUID_FIXUP` set (so `setfsuid(NOBODY)` succeeds without clearing `CAP_DAC_OVERRIDE`), `engage` returns `Some(Self)` while `std::fs::read(&capture)` remains `Ok`, making both `unreadable` and `root_unguarded` false and failing line 9163. The same assertion fails if `euid != 0` carries ambient `CAP_DAC_OVERRIDE` or `CAP_DAC_READ_SEARCH` (`engage` returns `None`, `geteuid() != 0`, so `root_unguarded` is false).
