## CONFIRMED

1. **Claim 4 is not done for `ARCHITECTURE.md` (and `ARCHITECTURE.md` contradicts `OPERATIONS.md` / the code on failed writes):**
   - Claim 4 states that both `OPERATIONS.md` and `ARCHITECTURE.md` name the part-written case and the unprobeable ask lock.
   - [ARCHITECTURE.md](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/ARCHITECTURE.md#L216-L225) only adds the unprobeable ask lock (`"and refuses while the stage's ask lock is held or cannot be probed (its question server may still be closing)."`). It does not mention the part-written receipt case anywhere.
   - Its existing text at [ARCHITECTURE.md](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/ARCHITECTURE.md#L218-L223) says the receipt `"stays when that append fails"` and `"a receipt that could not be written leaves that window open"`, which omits (and sits in tension with) [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/OPERATIONS.md#L1251) and [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/crates/devflow-cli/src/ask_server.rs#L1354-L1368), where a failed write whose cleanup unlink also fails leaves a part-written receipt behind on disk (whose existence still reads as taken and blocks `devflow start` until `devflow discard` removes it).

2. **Regression in `write_pickup_receipt` and mismatch with `OPERATIONS.md` when `symlink_metadata()` fails with a non-`NotFound` error:**
   - In [ask_server.rs](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/crates/devflow-cli/src/ask_server.rs#L1358-L1368), the new guard `path.symlink_metadata().is_ok_and(|found| !found.is_dir())` treats any `Err(_)` from `lstat` the same as `ErrorKind::NotFound`.
   - Relative to the previous commit (which warned whenever `remove_file` returned any error other than `NotFound`), if `std::fs::write` creates the file and fails mid-write (for example `EIO`/`ESTALE` on a failing disk or stale mount) and both `remove_file` and `symlink_metadata` then fail with that same error, the `"a part-written pickup receipt ... could not be removed"` stderr warning is suppressed even though a part-written receipt may still be on disk.
   - This also conflicts with [OPERATIONS.md](file:///tmp/claude-1000/s/984757561919/scratchpad/review557/snapshot4/OPERATIONS.md#L1251), which states `"or when a part-written one could not be removed (the server says so on stderr each time)"`: the initial `"could not write"` line is still printed, but the server does not report that a part-written receipt could not be removed or was left behind in that case. (Note: suppressing `Err(PermissionDenied)` avoids a false alarm on a `0000` directory where `write` could not have created the file, so the regression is specifically for non-`NotFound` `symlink_metadata` errors after file creation.)

## SUSPECTED

None.
