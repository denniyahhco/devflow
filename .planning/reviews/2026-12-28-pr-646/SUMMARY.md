# External review of PR #646 (container memory cap), 2026-12-28

Lanes: codex (GPT-6.3 Astra, medium) and pi (DeepSeek Flash, high), chosen by the operator; Antigravity was not used.
Challenge lens. Round 1 on b0dc32f, round 2 on eff2186. Commit f3db572 came after round 2 and was not reviewed again: it
restores the wrapper position that round 1 reviewed, and rewraps one paragraph.

## Fixed (#654)
- The wrapper gave the command /dev/null as stdin (both lanes; reproduced here).
- The advice named 12g whatever the cap was, and claimed the host ran out.
- A zero in the second cgroup counter hid a kill in the first (DeepSeek).
- Round 1 also asked for the install step inside the wrapper. That made an interrupt during the install get swallowed
  (round 2, both lanes), so it was put back outside in f3db572.

## Not adopted
- A flake row with a memory kill is always a harness failure, also when it was capped: by design, it measured nothing.
- The kill counter is cumulative: one wrapper runs per container, so the count is the container's.
- Rootless Docker that ignores the limit: this host uses cgroup v2 with systemd; CONTRIBUTING.md now says "where Docker
  can enforce it".
- A result file the wrapper cannot rewrite: needs a read-only file in the run's own directory.

## Left open
- When a flake row also hits its time limit, the campaign can relabel a memory kill as "capped". The row is still refused.
- A memory kill during the nextest install, or of the wrapper itself, prints no note.
- Exec mode passes no `-i`, so host stdin does not reach the container, as before.
