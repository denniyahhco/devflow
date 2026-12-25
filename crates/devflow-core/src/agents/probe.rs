//! The bounded probe subprocess a driver's `health` check runs its CLI through:
//! [`spawn_with_timeout`] kills a probe that does not exit in time, with its
//! process group, and fails closed when one outlives its leader. pi's
//! capability probe does not run through it yet (#572).

/// Bound on how long a `health`/`capabilities` probe subprocess may run
/// before being killed (43-REVIEW.md WR-02). The probes are local,
/// non-interactive, small-output commands — 5s is generous headroom, not a
/// tuned budget.
pub(super) const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// How often [`spawn_with_timeout`] polls the child for exit.
const PROBE_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);

// `AUDIT_ARCH_X86_64` from Linux's `audit.h`: `EM_X86_64` (62) plus the
// 64-bit and little-endian audit bits. `libc` exposes seccomp's structs but
// not this audit-ABI constant.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LINUX_AUDIT_ARCH_X86_64: u32 = 0xc000_003e;

#[cfg(unix)]
fn kill_probe_group(pid: u32) -> std::io::Result<bool> {
    let pid = pid as libc::pid_t;
    if pid <= 0 {
        return Ok(false);
    }
    if unsafe { libc::kill(-pid, libc::SIGKILL) } == 0 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(false)
    } else {
        Err(error)
    }
}

// Test-only breadcrumb recording which containment path `spawn_with_timeout`
// actually took, so a probe descendant that outlives the kill is explainable
// from the failure output alone rather than only by re-reading that function.
// `spawn_with_timeout` runs entirely on its caller's thread, so a thread-local
// keeps parallel tests from overwriting each other's record.
#[cfg(test)]
thread_local! {
    static LAST_PROBE_KILL_PATH: std::cell::RefCell<Option<(u32, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// Record the kill path for [`LAST_PROBE_KILL_PATH`]. In non-test builds this
/// is a no-op: `describe` is never called, so the diagnostic string is never
/// built and no production behaviour changes.
#[cfg(unix)]
fn record_probe_kill_path(leader_pid: u32, describe: impl FnOnce() -> String) {
    #[cfg(test)]
    LAST_PROBE_KILL_PATH.with(|slot| *slot.borrow_mut() = Some((leader_pid, describe())));
    #[cfg(not(test))]
    {
        let _ = (leader_pid, describe);
    }
}

/// On Linux, make the process group established by `CommandExt::process_group`
/// an inescapable containment boundary for the probe and every descendant it
/// forks. A probe is only a small, non-interactive query; it has no legitimate
/// reason to daemonize or rearrange process groups. Denying these two syscalls
/// before `exec` means a later group kill reaches every descendant that could
/// retain one of the probe pipes.
///
/// This runs in `pre_exec`, after std has placed the child in its dedicated
/// process group and before the requested program starts. It deliberately
/// allows every other syscall, so it does not turn the probe into a general
/// sandbox. If the kernel rejects the filter, `spawn` fails closed instead of
/// launching an uncontained Linux probe.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn install_linux_probe_process_group_guard() -> std::io::Result<()> {
    // Fail closed unless the filter sees native x86-64. Seccomp syscall
    // numbers are ABI-specific: x32 adds `__X32_SYSCALL_BIT`, so checking
    // `nr` without first checking `arch` would let it bypass the native
    // `setsid`/`setpgid` rules.
    let mut filter = [
        libc::sock_filter {
            code: (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16,
            jt: 0,
            jf: 0,
            k: std::mem::offset_of!(libc::seccomp_data, arch) as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            jt: 1,
            jf: 0,
            k: LINUX_AUDIT_ARCH_X86_64,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16,
            jt: 0,
            jf: 0,
            k: std::mem::offset_of!(libc::seccomp_data, nr) as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K) as u16,
            jt: 0,
            jf: 1,
            k: 0x4000_0000,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            jt: 0,
            jf: 1,
            k: libc::SYS_setsid as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            jt: 0,
            jf: 1,
            k: libc::SYS_setpgid as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::EPERM as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ALLOW,
        },
    ];
    let mut program = libc::sock_fprog {
        len: filter.len() as libc::c_ushort,
        filter: filter.as_mut_ptr(),
    };

    // `prctl` is async-signal-safe and this code performs no allocation or
    // locking, which is required for a `pre_exec` callback in a multithreaded
    // parent process.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == -1 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &mut program as *mut libc::sock_fprog,
        ) == -1
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn linux_group_has_live_member(group: u32) -> std::io::Result<bool> {
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == group {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some(close) = stat.rfind(')') else {
            continue;
        };
        let mut fields = stat[close + 1..].split_whitespace();
        let Some(state) = fields.next() else {
            continue;
        };
        let _ppid = fields.next();
        let Some(pgrp) = fields.next().and_then(|field| field.parse::<u32>().ok()) else {
            continue;
        };
        if pgrp == group && state != "Z" {
            return Ok(true);
        }
    }
    Ok(false)
}

type ProbePipeReceiver = std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>;

#[cfg(unix)]
fn probe_leader_exited_unreaped(pid: u32) -> std::io::Result<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if rc == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { info.si_pid() } != 0)
}

/// Begin consuming a probe pipe immediately. This keeps a verbose-but-valid
/// probe from blocking before it exits and, critically, leaves the caller with
/// a deadline even if an unsupported-platform descendant retains the pipe.
fn capture_probe_pipe(pipe: impl std::io::Read + Send + 'static) -> ProbePipeReceiver {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut pipe = pipe;
        let mut bytes = Vec::new();
        let result = pipe.read_to_end(&mut bytes).map(|_| bytes);
        let _ = sender.send(result);
    });
    receiver
}

fn collect_probe_pipe(
    receiver: ProbePipeReceiver,
    deadline: std::time::Instant,
    name: &str,
) -> std::io::Result<Vec<u8>> {
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    match receiver.recv_timeout(remaining) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("probe {name} pipe remained open after the deadline"),
        )),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            format!("probe {name} reader disconnected"),
        )),
    }
}

/// A probe whose leader exited while a process of its group still ran (#584
/// item 13). The group is killed; the probe is refused as not ready, never read
/// as a timeout, because it finished within its bound.
#[derive(Debug)]
pub(super) struct ProbeLeftLiveGroupMember;

impl std::fmt::Display for ProbeLeftLiveGroupMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the probe exited and left a process of its group running")
    }
}

impl std::error::Error for ProbeLeftLiveGroupMember {}

/// Run `cmd` to completion, killing it if it does not exit within `timeout`
/// (43-REVIEW.md WR-02). Without this, a blocked probe subprocess
/// (hung credential re-auth prompt, network stall) stalls `health()`/
/// `capabilities()` forever — for `capabilities()` specifically, an unbounded
/// hang is a de facto launch refusal that never surfaces as an `Err`, directly
/// contradicting the "this probe can never refuse a launch" contract.
///
/// On Linux x86-64, a pre-exec seccomp filter prevents the probe tree from calling
/// `setsid` or `setpgid`, so its dedicated process group remains a complete
/// kill boundary. Other platforms retain the group cleanup where available,
/// but cannot make that stronger claim without a platform-native job/tree
/// primitive. Their pipe readers are still deadline-bounded, so an escaped
/// pipe holder fails the probe closed rather than hanging `health()` or
/// `capabilities()`. Such an unsupported escape can leave a reader thread
/// waiting for the inherited descriptor; it cannot leave the caller waiting.
///
/// Every driver's `health` probe runs through here (#287), so a hung probe
/// returns `ErrorKind::TimedOut` instead of parking the caller.
pub(super) fn spawn_with_timeout(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    unsafe {
        // SAFETY: the callback only invokes `prctl` and reads/writes its
        // stack-local BPF program. It allocates nothing and takes no locks.
        std::os::unix::process::CommandExt::pre_exec(cmd, || {
            install_linux_probe_process_group_guard()
        });
    }
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stdout = child.stdout.take().ok_or_else(|| {
        std::io::Error::other("probe stdout was not piped despite Stdio::piped configuration")
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        std::io::Error::other("probe stderr was not piped despite Stdio::piped configuration")
    })?;
    let stdout_receiver = capture_probe_pipe(stdout);
    let stderr_receiver = capture_probe_pipe(stderr);
    let deadline = std::time::Instant::now() + timeout;
    loop {
        #[cfg(unix)]
        if probe_leader_exited_unreaped(child.id())? {
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            {
                let had_live_group_member = linux_group_has_live_member(child.id()).unwrap_or(true);
                let group_killed = kill_probe_group(child.id())?;
                record_probe_kill_path(child.id(), || {
                    format!(
                        "leader-exited-unreaped branch: had_live_group_member={had_live_group_member}, \
                         kill(-pgid, SIGKILL) reached the group={group_killed} \
                         (false means ESRCH: the group was already empty)"
                    )
                });
                let status = child.wait()?;
                if had_live_group_member {
                    // #584 item 13: the probe finished; it was not slow, so this is
                    // not a timeout, and the health check reports it as not ready.
                    return Err(std::io::Error::other(ProbeLeftLiveGroupMember));
                }
                let stdout = collect_probe_pipe(stdout_receiver, deadline, "stdout")?;
                let stderr = collect_probe_pipe(stderr_receiver, deadline, "stderr")?;
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
            {
                let stdout = match collect_probe_pipe(stdout_receiver, deadline, "stdout") {
                    Ok(stdout) => stdout,
                    Err(error) => {
                        let _ = kill_probe_group(child.id());
                        let _ = child.wait();
                        return Err(error);
                    }
                };
                let stderr = match collect_probe_pipe(stderr_receiver, deadline, "stderr") {
                    Ok(stderr) => stderr,
                    Err(error) => {
                        let _ = kill_probe_group(child.id());
                        let _ = child.wait();
                        return Err(error);
                    }
                };
                let status = child.wait()?;
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
        }
        #[cfg(not(unix))]
        if let Some(status) = child.try_wait()? {
            let stdout = collect_probe_pipe(stdout_receiver, deadline, "stdout")?;
            let stderr = collect_probe_pipe(stderr_receiver, deadline, "stderr")?;
            return Ok(std::process::Output {
                status,
                stdout,
                stderr,
            });
        }
        if std::time::Instant::now() >= deadline {
            #[cfg(unix)]
            {
                let group_killed = kill_probe_group(child.id())?;
                if !group_killed {
                    let _ = child.kill();
                }
                record_probe_kill_path(child.id(), || {
                    format!(
                        "deadline branch: kill(-pgid, SIGKILL) reached the group={group_killed}, \
                         child.kill() leader-only fallback used={} \
                         (the fallback cannot reach descendants)",
                        !group_killed
                    )
                });
            }
            #[cfg(not(unix))]
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("probe did not exit within {timeout:?}"),
            ));
        }
        std::thread::sleep(PROBE_POLL_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stub's file name: what the probe under test runs.
    const STUB: &str = "probe-stub";

    /// An executable stub in a fresh tempdir that sleeps for `sleep_secs`
    /// before it would ever print or exit — for exercising
    /// [`spawn_with_timeout`]'s kill path (43-REVIEW.md WR-02) without
    /// depending on a real hung agent CLI.
    fn stub_hanging_on_path(sleep_secs: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create stub dir");
        let stub = dir.path().join(STUB);
        let script = format!(
            "#!/bin/sh\nsleep {sleep_secs} &\nchild=$!\nprintf '%s\\n' \"$child\" > \"$0.pid\"\nwait \"$child\"\n"
        );
        crate::test_support::write_executable(&stub, &script);
        #[cfg(unix)]
        std::os::unix::fs::symlink("/usr/bin/sleep", dir.path().join("sleep"))
            .expect("link the required sleep utility into the isolated PATH");
        dir
    }

    fn stub_parent_exits_before_hanging_child(sleep_secs: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create stub dir");
        let stub = dir.path().join(STUB);
        let script = format!(
            "#!/bin/sh\nsleep {sleep_secs} &\nchild=$!\nprintf '%s\\n' \"$child\" > \"$0.pid\"\nexit 0\n"
        );
        crate::test_support::write_executable(&stub, &script);
        #[cfg(unix)]
        std::os::unix::fs::symlink("/usr/bin/sleep", dir.path().join("sleep"))
            .expect("link the required sleep utility into the isolated PATH");
        dir
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn stub_parent_exits_with_silent_same_group_child(sleep_secs: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create stub dir");
        let stub = dir.path().join(STUB);
        let script = format!(
            "#!/bin/sh\nsleep {sleep_secs} </dev/null >/dev/null 2>&1 &\nchild=$!\nprintf '%s\\n' \"$child\" > \"$0.pid\"\nexit 0\n"
        );
        crate::test_support::write_executable(&stub, &script);
        std::os::unix::fs::symlink("/usr/bin/sleep", dir.path().join("sleep"))
            .expect("link the required sleep utility into the isolated PATH");
        dir
    }

    /// Linux-only CR-01 fixture. Without the pre-exec guard, `setsid` moves
    /// the `sleep` child out of the probe group while it keeps the inherited
    /// stdout/stderr descriptors open after this shell exits. With the guard,
    /// the real `setsid` utility receives EPERM and exits instead.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn stub_parent_exits_after_attempting_setsid(sleep_secs: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create stub dir");
        let stub = dir.path().join(STUB);
        let script = format!(
            "#!/bin/sh\nsetsid sleep {sleep_secs} &\nchild=$!\nprintf '%s\\n' \"$child\" > \"$0.pid\"\nwait \"$child\"\nstatus=$?\nprintf '%s\\n' \"$status\" > \"$0.setsid-status.tmp\"\nmv \"$0.setsid-status.tmp\" \"$0.setsid-status\"\nexit 0\n"
        );
        crate::test_support::write_executable(&stub, &script);
        std::os::unix::fs::symlink("/usr/bin/sleep", dir.path().join("sleep"))
            .expect("link the required sleep utility into the isolated PATH");
        std::os::unix::fs::symlink("/usr/bin/setsid", dir.path().join("setsid"))
            .expect("link the required setsid utility into the isolated PATH");
        std::os::unix::fs::symlink("/usr/bin/mv", dir.path().join("mv"))
            .expect("link the required mv utility into the isolated PATH");
        dir
    }

    /// Linux-only CR-01 sibling fixture for a pure process-group escape.
    /// The Python child records whether `setpgid(0, 0)` succeeded, then would
    /// retain the inherited pipes after the shell parent exits. Unlike
    /// `setsid`, this proves the second syscall denied by the guard.
    /// The guard test runs the stub twice, so each call removes the previous
    /// call's status first and its wait loop waits for its own child.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn stub_parent_exits_after_attempting_setpgid(sleep_secs: u64) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("create stub dir");
        let stub = dir.path().join(STUB);
        let escape = dir.path().join("probe-stub.setpgid.py");
        let script = "#!/bin/sh\nrm -f \"$0.setpgid-status\"\npython3 \"$0.setpgid.py\" \"$0.setpgid-status\" &\nchild=$!\nprintf '%s\\n' \"$child\" > \"$0.pid\"\nwhile [ ! -e \"$0.setpgid-status\" ]; do :; done\nexit 0\n";
        let python = format!(
            "import os, sys, time\nstatus = sys.argv[1]\ndef publish(value):\n    with open(status + '.tmp', 'w', encoding='utf-8') as staged:\n        staged.write(value)\n    os.replace(status + '.tmp', status)\ntry:\n    os.setpgid(0, 0)\nexcept OSError as error:\n    publish(str(error.errno))\n    raise\npublish('0')\ntime.sleep({sleep_secs})\n"
        );
        crate::test_support::write_executable(&stub, script);
        std::fs::write(&escape, python).expect("write setpgid escape helper");
        std::os::unix::fs::symlink("/usr/bin/python3", dir.path().join("python3"))
            .expect("link the required Python utility into the isolated PATH");
        std::os::unix::fs::symlink("/usr/bin/rm", dir.path().join("rm"))
            .expect("link the required rm utility into the isolated PATH");
        dir
    }

    /// Decides whether a pipe-holder fixture's recorded escape status proves
    /// the guard denied the syscall: `0` means the escape succeeded.
    fn child_status_checked(status: &str) -> Result<(), String> {
        if status.trim().is_empty() {
            return Err(
                "the status file was read before its writer finished: it is empty".to_string(),
            );
        }
        if status.trim() == "0" {
            return Err(format!(
                "the escape syscall succeeded (status {:?})",
                status.trim()
            ));
        }
        Ok(())
    }

    #[test]
    fn a_status_file_held_open_empty_fails_the_status_check() {
        let dir = tempfile::tempdir().expect("create status dir");
        let status_path = dir.path().join("probe-stub.setpgid-status");
        // The writer has created the file but not written to it yet.
        let _writer = std::fs::File::create(&status_path).expect("create status file");
        let status = std::fs::read_to_string(&status_path).expect("read status file");
        assert_eq!(status, "");
        // The old `assert_ne!(status.trim(), "0")` check passes on this read.
        assert_ne!(status.trim(), "0");
        let verdict = child_status_checked(&status);
        let why = verdict.expect_err("an empty status must not pass the check");
        assert!(
            why.contains("empty"),
            "the refusal must name an empty status: {why}"
        );
    }

    /// The guard test runs the stub twice, so the second call starts with the
    /// first call's status file already in place. The stub
    /// must still wait for its own child's status, not exit on the old one.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_setpgid_fixture_waits_for_its_own_status_on_a_second_call() {
        let stub_dir = stub_parent_exits_after_attempting_setpgid(0);
        let status_path = stub_dir.path().join("probe-stub.setpgid-status");
        std::fs::write(&status_path, "stale\n").expect("write the first call's status");
        let exit = std::process::Command::new(stub_dir.path().join(STUB))
            .env("PATH", stub_dir.path())
            .status()
            .expect("run the setpgid stub");
        assert!(exit.success(), "the stub exits 0: {exit:?}");
        let status = std::fs::read_to_string(&status_path).expect("read status file");
        assert_eq!(
            status.trim(),
            "0",
            "the stub exited before its own child published: read {status:?}"
        );
    }

    /// Bound on a fixture writer publishing its status over a FIFO.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    const STATUS_PUBLISH_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

    /// Runs a fixture writer with a FIFO pre-created at its status path and
    /// returns the published status. A rename replaces the FIFO with the
    /// finished file, while an in-place `open` of the status path blocks on a
    /// FIFO no one reads, so this separates the two without timing. On the
    /// bound the writer is killed and reaped before the test fails.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn status_published_over_a_fifo(
        mut writer: std::process::Command,
        status_path: &std::path::Path,
        label: &str,
    ) -> String {
        use std::os::unix::fs::FileTypeExt;
        let made = std::process::Command::new("mkfifo")
            .arg(status_path)
            .status()
            .expect("run mkfifo");
        assert!(made.success(), "mkfifo exits 0: {made:?}");
        assert!(
            std::fs::symlink_metadata(status_path)
                .expect("stat the FIFO")
                .file_type()
                .is_fifo(),
            "the status path starts as a FIFO"
        );
        let mut child = writer
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the status writer");
        let started = std::time::Instant::now();
        let exit = loop {
            if let Some(exit) = child.try_wait().expect("poll the status writer") {
                break exit;
            }
            if started.elapsed() >= STATUS_PUBLISH_WAIT {
                child.kill().expect("kill the blocked status writer");
                child.wait().expect("reap the blocked status writer");
                panic!(
                    "the {label} status was written in place: the writer blocked opening the FIFO at the status path"
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(exit.success(), "the {label} writer exits 0: {exit:?}");
        let kind = std::fs::symlink_metadata(status_path)
            .expect("stat the published status")
            .file_type();
        assert!(
            kind.is_file(),
            "the {label} status is a regular file: {kind:?}"
        );
        std::fs::read_to_string(status_path).expect("read the published status")
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_setsid_fixture_publishes_its_status_by_rename() {
        let stub_dir = stub_parent_exits_after_attempting_setsid(0);
        let mut writer = std::process::Command::new(stub_dir.path().join(STUB));
        writer.env("PATH", stub_dir.path());
        let status = status_published_over_a_fifo(
            writer,
            &stub_dir.path().join("probe-stub.setsid-status"),
            "setsid",
        );
        assert_eq!(status.trim(), "0", "the setsid status: {status:?}");
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_setpgid_fixture_publishes_its_status_by_rename() {
        let stub_dir = stub_parent_exits_after_attempting_setpgid(0);
        let status_path = stub_dir.path().join("probe-stub.setpgid-status");
        let mut writer = std::process::Command::new(stub_dir.path().join("python3"));
        writer
            .arg(stub_dir.path().join("probe-stub.setpgid.py"))
            .arg(&status_path)
            .env("PATH", stub_dir.path());
        let status = status_published_over_a_fifo(writer, &status_path, "setpgid");
        assert_eq!(status.trim(), "0", "the setpgid status: {status:?}");
    }

    #[test]
    fn the_status_check_refuses_zero_and_accepts_a_signal_status() {
        assert!(child_status_checked("0\n").is_err());
        assert_eq!(child_status_checked("143\n"), Ok(()));
    }

    fn hanging_stub_child_pid(stub_dir: &tempfile::TempDir) -> u32 {
        std::fs::read_to_string(stub_dir.path().join("probe-stub.pid"))
            .expect("hanging stub records its sleep pid")
            .trim()
            .parse()
            .expect("hanging stub pid is numeric")
    }

    /// Diagnostic `/proc` snapshot for the probe-containment tests. A bare
    /// liveness bool cannot separate "the SIGKILL never reached this process
    /// group" from "it did, and this pid now names something else": that needs
    /// the process's state, parent, process group and command line.
    /// `starttime` is included so a `before`/`after` pair proves whether the
    /// pid was recycled between them.
    fn probe_proc_snapshot(pid: u32) -> String {
        let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) else {
            return format!("GONE (no /proc/{pid}/status)");
        };
        let field = |key: &str| {
            status
                .lines()
                .find(|line| line.starts_with(key))
                .map(|line| {
                    line.split_whitespace()
                        .skip(1)
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_else(|| "?".into())
        };
        // `/proc/<pid>/stat` past the comm field's closing paren runs state,
        // ppid, pgrp, session, ... with starttime the 20th of those (field 22
        // overall). `linux_group_has_live_member` reads pgrp at the same
        // offset, and `probe_proc_snapshot_separates_a_live_process_from_a_
        // reaped_one` pins it against a group this test created.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let past_comm = stat.rfind(')').map_or("", |close| &stat[close + 1..]);
        let stat_field = |index: usize| past_comm.split_whitespace().nth(index).unwrap_or("?");
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline"))
            .map(|raw| {
                let joined = raw
                    .split(|&byte| byte == 0)
                    .filter(|arg| !arg.is_empty())
                    .map(|arg| String::from_utf8_lossy(arg).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ");
                if joined.is_empty() {
                    "<empty>".to_string()
                } else {
                    joined
                }
            })
            .unwrap_or_else(|error| format!("<unreadable: {error}>"));
        format!(
            "PRESENT Name={} State={} PPid={} pgid={} starttime={} cmdline=[{cmdline}]",
            field("Name:"),
            field("State:"),
            field("PPid:"),
            stat_field(2),
            stat_field(19),
        )
    }

    /// Every process still in `group`, so a survivor reads as "the whole probe
    /// group outlived the SIGKILL" rather than only "this one pid did".
    #[cfg(target_os = "linux")]
    fn probe_group_snapshot(group: u32) -> String {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return "<unreadable /proc>".to_string();
        };
        let mut members = Vec::new();
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let Some(close) = stat.rfind(')') else {
                continue;
            };
            let mut fields = stat[close + 1..].split_whitespace();
            let state = fields.next().unwrap_or("?").to_string();
            let _ppid = fields.next();
            let Some(pgrp) = fields.next().and_then(|field| field.parse::<u32>().ok()) else {
                continue;
            };
            if pgrp == group {
                members.push(format!("{pid}(State={state})"));
            }
        }
        if members.is_empty() {
            "<no members left>".to_string()
        } else {
            members.join(" ")
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn probe_group_snapshot(_group: u32) -> String {
        "<process-group listing needs /proc>".to_string()
    }

    fn last_probe_kill_path() -> (Option<u32>, String) {
        super::LAST_PROBE_KILL_PATH.with(|slot| match slot.borrow().as_ref() {
            Some((leader_pid, path)) => (Some(*leader_pid), path.clone()),
            None => (
                None,
                "<never recorded: spawn_with_timeout returned without killing anything>"
                    .to_string(),
            ),
        })
    }

    /// Poll until the probe's recorded descendant is gone, then assert that it
    /// is. On failure, dump everything needed to tell the candidate causes
    /// apart: the 2026-09-22 flake
    /// (`.planning/debug/probe-sleep-survives-group-kill.md`, 1 in ~35
    /// container runs) was unexplainable precisely because this assertion used
    /// to print a bare pid and nothing else.
    ///
    /// Do NOT widen the two-second window to make a failure here go away. The
    /// probe kills with SIGKILL, which cannot be caught or deferred by the
    /// target; a descendant still running two seconds later is a containment
    /// defect, not a slow reap.
    fn assert_probe_descendant_reaped(
        pid: u32,
        what: &str,
        probe_error: &std::io::Error,
        stub_dir: &tempfile::TempDir,
    ) {
        let before = probe_proc_snapshot(pid);
        let started_polling = std::time::Instant::now();
        let reaped_by = started_polling + std::time::Duration::from_secs(2);
        let mut polls = 0u32;
        while crate::agent::agent_running(pid) && std::time::Instant::now() < reaped_by {
            polls += 1;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let still_running = crate::agent::agent_running(pid);
        let after = probe_proc_snapshot(pid);
        if !still_running {
            return;
        }
        let waited = started_polling.elapsed();
        let (leader_pid, kill_path) = last_probe_kill_path();
        let group = leader_pid.map_or_else(
            || "<no leader pid recorded>".to_string(),
            probe_group_snapshot,
        );
        let leader = leader_pid.map_or_else(|| "<unrecorded>".to_string(), |pid| pid.to_string());
        let pidfile = std::fs::read_to_string(stub_dir.path().join("probe-stub.pid"))
            .map(|raw| raw.trim().to_string())
            .unwrap_or_else(|error| format!("<unreadable: {error}>"));
        panic!(
            "{what}: pid {pid} was still running {waited:?} after spawn_with_timeout returned\n\
             \x20 probe error:      {probe_error} (kind {kind:?})\n\
             \x20 kill path:        {kill_path}\n\
             \x20 probe leader pid: {leader}\n\
             \x20 stub pidfile:     {pidfile}\n\
             \x20 polls:            {polls} x 20ms\n\
             \x20 survivor before:  {before}\n\
             \x20 survivor after:   {after}\n\
             \x20 leader group now: {group}\n\
             Read `kill path` first. `reached the group=false` means the group \
             was already empty (ESRCH) and the leader-only `child.kill()` \
             fallback ran, which by construction cannot reach this descendant. \
             If the group kill did reach the group, compare `survivor after`'s \
             pgid against the probe leader pid: a different pgid means the \
             descendant left the group despite the pre-exec seccomp guard on \
             setsid/setpgid. Same pgid with State=D means the SIGKILL is \
             pending on a task in uninterruptible sleep — delivery is late, not \
             lost. State=Z means `agent_running` counted a zombie as alive, \
             which it is written not to do. GONE while the poll still reported \
             it running means `/proc/<pid>/status` was unreadable and \
             `is_zombie` defaulted to not-a-zombie, so the pid was already \
             fully reaped. A Name or cmdline that is not the stub's `sleep`, or \
             a starttime that differs between `before` and `after`, means this \
             pid was recycled and probe containment is not implicated.",
            kind = probe_error.kind(),
        );
    }

    /// Negative control for the containment diagnostics themselves. A snapshot
    /// that always printed `GONE`, or that read the wrong `stat` field as the
    /// process group, would quietly turn every future containment failure back
    /// into "no information" — the exact hole this session was opened to close.
    /// So: one process that must read as present in a group this test created,
    /// and the same pid after reaping, which must read as gone.
    #[cfg(unix)]
    #[test]
    fn probe_proc_snapshot_separates_a_live_process_from_a_reaped_one() {
        use std::os::unix::process::CommandExt;
        let mut command = std::process::Command::new("/usr/bin/sleep");
        command.arg("30").process_group(0);
        let mut child = command.spawn().expect("spawn the control sleep");
        let pid = child.id();
        // Until the child execs, /proc shows this test binary's cmdline, not
        // `sleep 30` (CI failure 2026-09-24). Wait for the exec first (25-11).
        assert!(
            crate::test_support::wait_for_exec_visibility(
                pid,
                "sleep",
                crate::test_support::EXEC_VISIBILITY_WAIT,
                crate::test_support::EXEC_VISIBILITY_POLL,
            ),
            "pid {pid}: exec visibility timed out before the control sleep became readable"
        );
        let present = probe_proc_snapshot(pid);
        child.kill().expect("kill the control sleep");
        child.wait().expect("reap the control sleep");
        let gone = probe_proc_snapshot(pid);
        assert!(
            present.starts_with("PRESENT"),
            "a live process must read as present: {present}"
        );
        assert!(
            present.contains("sleep 30"),
            "the snapshot must show the real command line: {present}"
        );
        assert!(
            present.contains(&format!("pgid={pid}")),
            "the snapshot must read stat's pgrp field, and process_group(0) makes this child its own leader: {present}"
        );
        assert!(
            gone.starts_with("GONE"),
            "a reaped pid must read as gone, otherwise the snapshot cannot disconfirm survival: {gone}"
        );
    }

    /// 43-REVIEW.md WR-02: a hung probe subprocess must be killed within its
    /// bound, not stall the caller forever. Uses a short custom timeout
    /// (well under the stub's `sleep 10`) so the test itself stays fast —
    /// the production `PROBE_TIMEOUT` constant is exercised by the drivers'
    /// `health()` call sites, not re-tested at its full duration here.
    #[test]
    fn spawn_with_timeout_kills_a_hung_child() {
        let stub_dir = stub_hanging_on_path(10);
        let mut cmd = std::process::Command::new(stub_dir.path().join(STUB));
        let start = std::time::Instant::now();
        let err = spawn_with_timeout(&mut cmd, std::time::Duration::from_millis(200))
            .expect_err("a child sleeping 10s must not be allowed to finish under a 200ms bound");
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        let pid = hanging_stub_child_pid(&stub_dir);
        assert_probe_descendant_reaped(
            pid,
            "the timed-out probe's sleep descendant must be dead",
            &err,
            &stub_dir,
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "the timeout must actually bound the wait, not merely be advisory: took {:?}",
            start.elapsed()
        );
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn spawn_with_timeout_kills_a_silent_same_group_descendant_after_parent_exit() {
        let stub_dir = stub_parent_exits_with_silent_same_group_child(60);
        let mut cmd = std::process::Command::new(stub_dir.path().join(STUB));
        let start = std::time::Instant::now();
        let err = spawn_with_timeout(&mut cmd, std::time::Duration::from_millis(200))
            .expect_err("a silent same-group descendant must make the probe fail closed");
        // #584 item 13: the leader finished, so this is not a timeout.
        assert_ne!(err.kind(), std::io::ErrorKind::TimedOut, "{err}");
        assert!(
            err.get_ref()
                .is_some_and(|inner| inner.is::<ProbeLeftLiveGroupMember>()),
            "{err}"
        );
        let pid = hanging_stub_child_pid(&stub_dir);
        assert_probe_descendant_reaped(
            pid,
            "the silent same-group descendant must be dead",
            &err,
            &stub_dir,
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "a silent descendant must not block the probe: took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn spawn_with_timeout_kills_a_descendant_after_its_parent_exits() {
        let stub_dir = stub_parent_exits_before_hanging_child(10);
        let mut cmd = std::process::Command::new(stub_dir.path().join(STUB));
        let start = std::time::Instant::now();
        let err = spawn_with_timeout(&mut cmd, std::time::Duration::from_millis(200))
            .expect_err("a pipe-holding descendant must keep the probe from succeeding");
        // #584 item 13: on Linux x86_64 the exited leader is seen with its child
        // still alive, which is not a timeout; elsewhere the held pipes run the
        // probe into its deadline.
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert!(
            err.get_ref()
                .is_some_and(|inner| inner.is::<ProbeLeftLiveGroupMember>()),
            "{err}"
        );
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        let pid = hanging_stub_child_pid(&stub_dir);
        assert_probe_descendant_reaped(
            pid,
            "the parent-exit probe's sleep descendant must be dead",
            &err,
            &stub_dir,
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "a parent-exit descendant must not make output draining unbounded: took {:?}",
            start.elapsed()
        );
    }

    /// CR-01 regression and negative control. The unguarded direct command
    /// proves this host's `setsid` utility can create a session; the same
    /// utility inside a probe must instead be denied before it can retain the
    /// probe pipes from a different process group. The probe is run twice, as a
    /// driver's health and capability probes run it, and must return promptly.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn probe_rejects_a_setsid_pipe_holder_before_parent_exit() {
        const NAME: &str =
            "agents::probe::tests::probe_rejects_a_setsid_pipe_holder_before_parent_exit";
        if crate::test_support::in_child_test(NAME) {
            let start = std::time::Instant::now();
            // Twice, as a driver's health probe and its capability probe each ran it.
            // The stub waits for its denied child, so nothing outlives it and the
            // probe completes.
            for call in 1..=2 {
                let mut cmd = std::process::Command::new(STUB);
                let output = spawn_with_timeout(&mut cmd, PROBE_TIMEOUT);
                assert!(output.is_ok(), "call {call}: {output:?}");
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(2),
                "an attempted setsid escape must not consume the five-second probe timeout: took {:?}",
                start.elapsed()
            );
            return;
        }

        let stub_dir = stub_parent_exits_after_attempting_setsid(60);
        let control = std::process::Command::new(stub_dir.path().join("setsid"))
            .arg(stub_dir.path().join("sleep"))
            .arg("0")
            .status()
            .expect("the unguarded negative control must run setsid");
        assert!(
            control.success(),
            "the unguarded negative control must create a session; otherwise this fixture does not exercise an escape-capable utility"
        );

        let output = crate::test_support::run_test_in_child(NAME, stub_dir.path(), &[]);
        crate::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);

        let status = std::fs::read_to_string(stub_dir.path().join("probe-stub.setsid-status"))
            .expect("the guarded fixture records the setsid exit status");
        child_status_checked(&status).unwrap_or_else(|why| {
            panic!(
                "the guarded probe must deny the escape syscall rather than merely timing out after it succeeds; probe-stub.setsid-status: {why}"
            )
        });
        let pid = hanging_stub_child_pid(&stub_dir);
        assert!(
            !crate::agent::agent_running(pid),
            "the attempted escape process must be reaped: pid {pid}"
        );
    }

    /// CR-01's process-group sibling: `setpgid(0, 0)` creates a different
    /// group without creating a session. The unguarded control must work; the
    /// probe version must be denied, and both runs of the probe must return
    /// before the production timeout elapses.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn probe_rejects_a_setpgid_pipe_holder_before_parent_exit() {
        const NAME: &str =
            "agents::probe::tests::probe_rejects_a_setpgid_pipe_holder_before_parent_exit";
        if crate::test_support::in_child_test(NAME) {
            let start = std::time::Instant::now();
            // Twice, as a driver's health probe and its capability probe each ran it.
            // The stub exits once its child has published, so the denied child can
            // still be on its way out: the probe completes, or fails closed on it.
            for call in 1..=2 {
                let mut cmd = std::process::Command::new(STUB);
                let output = spawn_with_timeout(&mut cmd, PROBE_TIMEOUT);
                let left_a_member = output.as_ref().is_err_and(|error| {
                    error
                        .get_ref()
                        .is_some_and(|inner| inner.is::<ProbeLeftLiveGroupMember>())
                });
                assert!(output.is_ok() || left_a_member, "call {call}: {output:?}");
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(2),
                "an attempted setpgid escape must not consume the five-second probe timeout: took {:?}",
                start.elapsed()
            );
            return;
        }

        let stub_dir = stub_parent_exits_after_attempting_setpgid(60);
        let control = std::process::Command::new(stub_dir.path().join("python3"))
            .args(["-c", "import os; os.setpgid(0, 0)"])
            .status()
            .expect("the unguarded negative control must run Python");
        assert!(
            control.success(),
            "the unguarded negative control must create a process group; otherwise this fixture does not exercise an escape-capable utility"
        );

        let output = crate::test_support::run_test_in_child(NAME, stub_dir.path(), &[]);
        crate::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);

        let status_path = stub_dir.path().join("probe-stub.setpgid-status");
        let status_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !status_path.exists() && std::time::Instant::now() < status_deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let status = std::fs::read_to_string(&status_path)
            .expect("the guarded fixture records the setpgid exit status");
        child_status_checked(&status).unwrap_or_else(|why| {
            panic!(
                "the guarded probe must deny setpgid rather than merely timing out after it succeeds; {}: {why}",
                status_path.display()
            )
        });
        let pid = hanging_stub_child_pid(&stub_dir);
        // One reading decides: the poll hands back the observation that ended
        // it, so a second, later read cannot contradict the one that stopped
        // the wait. The /proc snapshots at that reading and at the assertion,
        // with the elapsed time, separate a recycled pid (another `starttime`),
        // a zombie and a process the kill never reached.
        let wait_started = std::time::Instant::now();
        let reaped_by = wait_started + std::time::Duration::from_secs(2);
        let (still_running, at_decisive_reading) = loop {
            let running = crate::agent::agent_running(pid);
            if !running || std::time::Instant::now() >= reaped_by {
                break (running, probe_proc_snapshot(pid));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let elapsed = wait_started.elapsed();
        assert!(
            !still_running,
            "the attempted group-escape process must be reaped: pid {pid} still running after {elapsed:?}; /proc at the decisive reading: {at_decisive_reading}; /proc at the assertion: {}",
            probe_proc_snapshot(pid)
        );
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn linux_probe_filter_rejects_the_x32_setsid_abi() {
        const NAME: &str = "agents::probe::tests::linux_probe_filter_rejects_the_x32_setsid_abi";
        if crate::test_support::in_child_test(NAME) {
            install_linux_probe_process_group_guard().expect("install probe filter");
            let x32_setsid = 0x4000_0000u64 + libc::SYS_setsid as u64;
            let result = unsafe { libc::syscall(x32_setsid as libc::c_long) };
            assert_eq!(result, -1, "x32 setsid must not execute");
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::EPERM),
                "the filter, not this host's x32 support, must reject the syscall"
            );
            return;
        }

        let dir = tempfile::tempdir().expect("child path directory");
        let output = crate::test_support::run_test_in_child(NAME, dir.path(), &[]);
        crate::test_support::assert_child_ran_exactly_one_passing_test(&output, NAME);
    }
}
