# Fixed Linux x86_64 capability-denial probe

An engine-free synthetic process experiment, **not a browser sandbox, renderer integration, or permission to run visited-site JavaScript**. Existing `renderer_process::Policy::HostileSite` remains rejected before spawning anything. Windows JobObject containment limits resources and lifetime, not filesystem/network access; this probe does not alter it or claim a Windows AppContainer. Linux Landlock and namespacing are not assumed or silently substituted. The tested cloud environment's Landlock ABI query returned ENOSYS, so this slice uses only an independent seccomp allowlist.

## Boundary

* Only the compiled-in `--fixed-synthetic-worker` launches a fixed test program, with an empty environment and exactly three anonymous pipe descriptors. No real credential, sensitive file, website, URL, script, arbitrary path or external endpoint is used. Linux x86_64 LP64 only; unsupported compiler/OS or failed seccomp setup fails closed.
* The unprivileged child checks empty environment, then enables `no_new_privs` and installs an architecture-checked default-deny seccomp-BPF filter **after** ordinary executable loading but **before** the `READY` receipt. The only allowed syscalls are `read` on stdin, `write` on stdout, and `exit`/`exit_group`. Everything else returns EACCES; wrong architecture kills the process. This exceedingly restrictive syscall set cannot run our actual JS engine/renderer and is not an engine-ready allowlist.
* The host creates only its own isolated synthetic file, verifies ordinary host read/write-open succeeds, then independently checks the exact child via `/proc`: same unprivileged UID/GID, zero permitted/effective/ambient capabilities, no_new_privs, seccomp mode and one additional filter, precisely the three expected pipe descriptors. The child cannot access the canary, create IPv4 or Unix sockets, fork, call same-UID `setuid`, query UID, or write stderr. Socket creation tests never connect or send packets. The write-open test uses no truncate/create and never writes even on a policy failure. An unexpected fork child would immediately exit without additional activity; any unexpected return fails the probe. No privilege elevation/host settings are attempted.
* Host mediation accepts one fixed byte only after the actual OS witness. Each synthetic navigation generation owns exactly one process and an opaque host-side session identity. Revocation kills/reaps the exact prior owned child before spawning a new generation; stale session completion is rejected before any pipe write. A kill/wait failure retains ownership and permanently retires the broker from dispatch or spawning; an explicit revoke may retry cleanup only. Timeouts and wrong receipts fail closed. There is no browser origin authority in this fixture; real origin-based policies, navigation, subresource mediation, cookie/credential brokers, service worker/DOM APIs, and renderer startup need separate design and adversarial verification. No generic path, OS syscall or network capability is exposed to page content.

## Run (unprivileged Linux x86_64)

```sh
probe_dir=$(mktemp -d)
cc -std=c17 -O2 -Wall -Wextra -Werror -pedantic sandbox_probe/probe.c -o "$probe_dir/fixed-probe"
FIXTURE_PROBE_EXECUTABLE="$probe_dir/fixed-probe" python3 -B sandbox_probe/test_probe.py
```

The path must be the exact locally compiled and reviewed test binary, not a downloaded or untrusted executable. Tests report actual kernel/filter/pipe witness, fixed denial receipt, canary preservation, stale navigation revocation, rejection of nonfixture arguments/nonempty synthetic environment, and wrong ack refusal, and a synthetic host kill/wait failure that cannot release ownership or spawn another process. A read-only normal hosted test is gated separately. This proves the specified narrow resource-denial behavior for the **fixed native program** only. The regular browser and native developer fixture remain unchanged.
