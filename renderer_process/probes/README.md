# Windows AppContainer capability probe (not a browser sandbox)

This isolated C++/Win32 probe tests whether the documented per-user AppContainer launch path can be used on a given Windows host. It is not part of the production renderer or release pipeline. `Policy::HostileSite` must continue to return `UnsupportedSandbox` before process creation.

## Run on a disposable Windows development host

Use an x64 Visual Studio Developer PowerShell (C++ workload + Windows SDK). No administrator access, Windows feature activation, firewall changes, AppContainer loopback exemption or private data is required. Build and run the test executable from a temporary directory, not the repository:

```powershell
$source = (Resolve-Path renderer_process/probes/windows_appcontainer.cpp).Path
$out = Join-Path ([IO.Path]::GetTempPath()) ('space-browser-probe-build-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $out | Out-Null
cl.exe /nologo /std:c++20 /EHsc /W4 /MT /utf-8 /D_WIN32_WINNT=0x0A00 "/Fo$out\probe.obj" "/Fe$out\probe.exe" $source
if ($LASTEXITCODE -ne 0) { throw 'Probe compilation failed.' }
& "$out\probe.exe"
if ($LASTEXITCODE -ne 0) { throw 'AppContainer unavailable or invariant failed; unsafe origin policy remains disabled.' }
```

The parent creates a unique disposable per-user AppContainer profile with no capability SIDs. It owns a new temporary directory, copies **only the probe executable**, and adds the new SID read/execute grants only to the owned runtime location. It creates a separate synthetic private sentinel with an explicit owner/SYSTEM DACL and proves it can read that file itself. The parent starts a TCP listener on an ephemeral localhost port and independently proves it is reachable before testing the child. No real files, user credentials or external network requests are used.

Creation uses `STARTUPINFOEXW`, `PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`, and an explicit `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (stdout and NUL stdin only). A synthetic unrelated inheritable event serves as a negative control. The child receives only a deterministic environment with Windows system directory and owned synthetic workspace paths. The actual child process is created suspended, assigned to a job limiting one process, per-process memory to 128 MiB, and kill-on-close; then the parent queries actual job limits, membership, token AppContainer flag, exact profile SID, and zero capability groups before resumption. Exit and IPC are bounded. Cleanup targets only the owned temporary workspace and profile; it is not a system-wide policy operation.

The exact pass requires runtime denial of the private file (`ERROR_ACCESS_DENIED`), reachable loopback (`WSAEACCES`), absent synthetic unrelated event handle, absent parent-only synthetic environment variable, and a bounded exact report from the child. Merely creating a profile or observing a token is not proof of those access restrictions. Connection timeout is inconclusive, not success. Unexpected startup, token, handle or deadline failure is unsupported; no degraded fallback is allowed.

Even a passing result on one host is not complete browser sandbox qualification. The broker still needs audited per-document process/callback lifecycle, trusted executable staging/update, explicit IPC handle allowlist, LPAC attack-surface evaluation, external network/registry/broker tests, and an independent Windows version matrix. Trusted local fixtures remain the only execution policy available today.

Microsoft API contracts: [Launch an AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer), [CreateProcessW](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw), [UpdateProcThreadAttribute](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute), [SECURITY_CAPABILITIES](https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-security_capabilities).

## Observed qualification status

One Windows x64 development-host run compiled with MSVC `/W4 /WX /MT` and launched the child with the real profile SID and zero capabilities. Its actual file open returned access denied, unrelated inherited-event handle was absent, and the synthetic parent-only environment variable was absent. The 5-second nonblocking connection to the parent's proven listener timed out rather than returning an explicit access-denied socket error; the parent observed no queued child connection and successful loopback connect/accept controls before and after the probe. The probe therefore returned **exit 19** internally (overall nonzero): network denial is inconclusive, and browser hostile-site policy is still denied. No system policy or user data was changed.
