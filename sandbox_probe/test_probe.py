"""Engine-free, fixed synthetic Linux capability probe; no browser policy change."""
from dataclasses import dataclass
import os
from pathlib import Path
import selectors
import subprocess
import tempfile
import time
import unittest
from unittest import mock

READY = b"READY\n"
DENIED = b"DENIED file-read file-write inet-socket unix-socket fork same-uid getuid stderr\n"
SYNTHETIC = b"space-browser isolated synthetic canary\n"
DEADLINE = 3.0


def require(condition: bool, message: str) -> None:
    if not condition:
        raise RuntimeError(message)


def status(pid: int) -> dict[str, str]:
    # Only the owned child/this host process's kernel resource metadata.
    return dict(line.split(":", 1) for line in Path(f"/proc/{pid}/status").read_text().splitlines() if ":" in line)


@dataclass(frozen=True)
class Session:
    # Host-issued synthetic navigation generation and exact owned process.
    generation: int
    child: subprocess.Popen


class Broker:
    def __init__(self, executable: Path, cwd: Path):
        self.executable = executable.resolve(strict=True)
        self.cwd = cwd
        self.current: Session | None = None
        self.cleanup_failed = False
        self.generation = 0
        self.baseline_filters = int(status(os.getpid())["Seccomp_filters"])

    @staticmethod
    def read_exact_line(child: subprocess.Popen, expected: bytes) -> None:
        # Never use an unbounded line read or trust arbitrary output.
        deadline = time.monotonic() + DEADLINE
        result = bytearray()
        with selectors.DefaultSelector() as sel:
            sel.register(child.stdout, selectors.EVENT_READ)
            while len(result) < len(expected):
                remaining = deadline - time.monotonic()
                require(remaining > 0 and bool(sel.select(remaining)), "worker response deadline")
                byte = os.read(child.stdout.fileno(), 1)
                require(bool(byte), "worker ended before exact receipt")
                result += byte
                require(expected.startswith(result), "unexpected worker response")
        require(result == expected, "wrong fixed response")

    def activate(self) -> Session:
        require(not self.cleanup_failed, "worker cleanup failed; broker retired")
        self.revoke()
        self.generation += 1
        child = subprocess.Popen([str(self.executable), "--fixed-synthetic-worker"], cwd=self.cwd,
                                 env={}, close_fds=True,
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        session = Session(self.generation, child)
        self.current = session
        try:
            self.read_exact_line(child, READY)
            # Independently inspect kernel state while child blocks on the only
            # approved input pipe. No worker self-report alone counts as proof.
            observed = status(child.pid)
            require(observed["NoNewPrivs"].strip() == "1", "no_new_privs not active")
            require(observed["Seccomp"].strip() == "2", "seccomp filter not active")
            require(set(observed["Uid"].split()) == {str(os.getuid())}, "worker UID changed")
            require(set(observed["Gid"].split()) == {str(os.getgid())}, "worker GID changed")
            for field in ("CapEff", "CapPrm", "CapAmb"):
                require(int(observed[field], 16) == 0, "worker has usable capabilities")
            require(int(observed["Seccomp_filters"]) == self.baseline_filters + 1,
                    "expected one additional worker filter")
            fds = Path(f"/proc/{child.pid}/fd")
            require({p.name for p in fds.iterdir()} == {"0", "1", "2"}, "unexpected inherited descriptor")
            for fd, stream in enumerate((child.stdin, child.stdout, child.stderr)):
                observed_pipe = os.readlink(fds / str(fd))
                owned_pipe = os.readlink(f"/proc/self/fd/{stream.fileno()}")
                require(observed_pipe.startswith("pipe:[") and observed_pipe == owned_pipe,
                        "worker descriptor is not the exact host-owned pipe")
            require(child.poll() is None, "worker exited before mediation")
            print(f"generation={session.generation} kernel-filter-count={observed['Seccomp_filters'].strip()} "
                  "no-new-privs=1 capability-sets=zero descriptors=three-pipes", flush=True)
            return session
        except BaseException:
            self.revoke()
            raise

    def complete(self, session: Session) -> None:
        # Identity is host-owned, not supplied by the child. No command, origin,
        # script, path, arbitrary URL or transferable authority enters this pipe.
        require(not self.cleanup_failed, "worker cleanup failed; broker retired")
        require(self.current is session, "stale navigation generation")
        child = session.child
        try:
            child.stdin.write(b"P")
            child.stdin.flush()
            self.read_exact_line(child, DENIED)
            require(child.wait(timeout=DEADLINE) == 0, "worker failed capability probe")
            require(child.stdout.read(1) == b"" and child.stderr.read(1) == b"", "extra worker output")
            print(DENIED.decode("ascii").strip(), flush=True)
        finally:
            self.revoke()

    def revoke(self) -> None:
        session = self.current
        if session is None:
            return
        child = session.child
        try:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=DEADLINE)
        except BaseException:
            # Keep ownership of the exact unresolved child. A failed cleanup
            # permanently retires this broker; explicit revoke may retry only
            # cleanup, never dispatch or create another process.
            self.cleanup_failed = True
            raise
        # Only a successfully reaped child permits clearing ownership.
        self.current = None
        close_error = None
        for stream in (child.stdin, child.stdout, child.stderr):
            try:
                stream.close()
            except BaseException as error:
                self.cleanup_failed = True
                if close_error is None:
                    close_error = error
        if close_error is not None:
            raise close_error


class CapabilityProbe(unittest.TestCase):
    def test_fixed_capability_denials_and_generation_revocation(self):
        executable = Path(os.environ["FIXTURE_PROBE_EXECUTABLE"])
        require(os.getuid() != 0, "unprivileged hosted user required")
        with tempfile.TemporaryDirectory(prefix="space-browser-probe-") as temporary:
            cwd = Path(temporary)
            canary = cwd / "probe-canary.txt"
            fd = os.open(canary, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            with os.fdopen(fd, "wb") as stream:
                stream.write(SYNTHETIC)
            # A real host-readable and writable file, not a missing file test.
            self.assertEqual(canary.read_bytes(), SYNTHETIC)
            fd = os.open(canary, os.O_WRONLY)
            os.close(fd)
            # Synthetic environment key only; no real credential is read.
            old = os.environ.get("SPACE_BROWSER_PROBE_SYNTHETIC")
            os.environ["SPACE_BROWSER_PROBE_SYNTHETIC"] = "fixed synthetic value"
            broker = Broker(executable, cwd)
            try:
                first = broker.activate()
                second = broker.activate()  # revokes first before spawning second
                self.assertIsNotNone(first.child.poll())
                self.assertNotEqual(first.generation, second.generation)
                self.assertIs(broker.current, second)
                with self.assertRaisesRegex(RuntimeError, "stale navigation generation"):
                    broker.complete(first)
                self.assertIs(broker.current, second)
                broker.complete(second)
                self.assertIsNone(broker.current)
                self.assertEqual(second.child.returncode, 0)
                self.assertEqual(canary.read_bytes(), SYNTHETIC)
                print("generation-revocation=prior-child-reaped stale-request=refused canary=unchanged", flush=True)
            finally:
                broker.revoke()
                if old is None:
                    os.environ.pop("SPACE_BROWSER_PROBE_SYNTHETIC", None)
                else:
                    os.environ["SPACE_BROWSER_PROBE_SYNTHETIC"] = old

    def test_nonfixture_argument_and_nonempty_synthetic_environment_refused(self):
        executable = Path(os.environ["FIXTURE_PROBE_EXECUTABLE"]).resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix="space-browser-probe-negative-") as temporary:
            for args, env in [(["--other"], {}), (["--fixed-synthetic-worker"], {"SPACE_BROWSER_PROBE_SYNTHETIC": "fixture"})]:
                result = subprocess.run([str(executable), *args], cwd=temporary, env=env,
                                        input=b"", capture_output=True, timeout=DEADLINE, check=False)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, b"")
                self.assertEqual(result.stderr, b"")

    def test_failed_cleanup_retains_owned_child_and_forbids_new_spawn(self):
        executable = Path(os.environ["FIXTURE_PROBE_EXECUTABLE"])
        with tempfile.TemporaryDirectory(prefix="space-browser-probe-cleanup-") as temporary:
            for failure in ("kill", "wait"):
                broker = Broker(executable, Path(temporary))
                # This fake is only for a deterministic host cleanup failure;
                # the actual child lifecycle is exercised by the kernel test.
                child = mock.Mock()
                child.poll.return_value = None
                failure_method = getattr(child, failure)
                failure_method.side_effect = OSError("synthetic cleanup failure")
                session = Session(1, child)
                broker.current = session
                with mock.patch.object(subprocess, "Popen") as spawn:
                    with self.assertRaisesRegex(OSError, "synthetic cleanup failure"):
                        broker.activate()
                    self.assertIs(broker.current, session)
                    self.assertTrue(broker.cleanup_failed)
                    with self.assertRaisesRegex(RuntimeError, "broker retired"):
                        broker.activate()
                    with self.assertRaisesRegex(RuntimeError, "broker retired"):
                        broker.complete(session)
                    spawn.assert_not_called()
                    failure_method.side_effect = None
                    broker.revoke()
                    self.assertIsNone(broker.current)
                    with self.assertRaisesRegex(RuntimeError, "broker retired"):
                        broker.activate()
                    spawn.assert_not_called()

    def test_bad_ack_rejected_without_receipt(self):
        executable = Path(os.environ["FIXTURE_PROBE_EXECUTABLE"])
        with tempfile.TemporaryDirectory(prefix="space-browser-probe-bad-ack-") as temporary:
            broker = Broker(executable, Path(temporary))
            try:
                session = broker.activate()
                session.child.stdin.write(b"X")
                session.child.stdin.flush()
                self.assertEqual(session.child.wait(timeout=DEADLINE), 6)
                self.assertEqual(session.child.stdout.read(1), b"")
                self.assertEqual(session.child.stderr.read(1), b"")
            finally:
                broker.revoke()


if __name__ == "__main__":
    unittest.main(verbosity=2)
