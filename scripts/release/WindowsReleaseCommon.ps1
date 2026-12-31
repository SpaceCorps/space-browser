# Shared verification primitives. No signing credentials, no certificate stores modified.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$script:Support = Join-Path $PSScriptRoot 'release_support.py'
function Assert-ReleaseIdentity([string]$Tag,[string]$Commit,[string]$Sha256) {
    if ($Tag -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or $Commit -cnotmatch '^[0-9a-f]{40}$' -or $Sha256 -cnotmatch '^[0-9a-f]{64}$') { throw 'Expected an exact release tag, commit and SHA-256.' }
}
function Get-SdkTool([string]$Name,[string]$Explicit) {
    if ($Name -notin @('signtool.exe','makeappx.exe')) { throw 'Unexpected SDK tool.' }
    if ($Explicit) {
        $tool=Get-Item -LiteralPath $Explicit -ErrorAction Stop
        if ($tool.PSIsContainer -or $tool.Name -ine $Name) { throw 'Invalid SDK tool path.' }
        return $tool.FullName
    }
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $candidates = @(Get-ChildItem -LiteralPath $kits -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^10\.0\.[0-9]+\.[0-9]+$' } | Sort-Object { [version]$_.Name } -Descending | ForEach-Object { Join-Path $_.FullName "x64\$Name" } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
    if ($candidates.Count -eq 0) { throw "$Name from the Windows SDK is required." }
    return $candidates[0]
}
function Invoke-Checked([string]$Executable,[string[]]$Arguments,[string]$Failure) {
    # Argument array, never string-eval or a shell built from input. Suppress arbitrary artifact metadata.
    & $Executable @Arguments 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw $Failure }
}
function Invoke-Support([string[]]$Arguments) {
    & python $script:Support @Arguments
    if ($LASTEXITCODE -ne 0) { throw 'Release assembly/validation failed.' }
}
function Assert-ExeVersion([string]$Path,[string]$Tag,[string]$Commit) {
    $expected='space-browser {0} ({1})' -f $Tag.Substring(1),$Commit.Substring(0,12)
    $actual = @(& $Path --version)
    if ($LASTEXITCODE -ne 0 -or ($actual -join "`n").Trim() -cne $expected) { throw 'Packaged executable version/commit mismatch.' }
}
function Assert-Signature([string]$Path,[string]$SignTool) {
    # /pa public Authenticode trust, /all verify signatures, /tw missing timestamp is a warning and nonzero exit.
    Invoke-Checked $SignTool @('verify','/pa','/all','/tw',$Path) 'Native Authenticode/timestamp trust verification failed.'
}
function Assert-ExePublisher([string]$Path,[string]$SignTool,[string]$Publisher) {
    Assert-Signature $Path $SignTool
    $sig=Get-AuthenticodeSignature -LiteralPath $Path
    if ($sig.Status -ne 'Valid' -or $null -eq $sig.SignerCertificate -or $null -eq $sig.TimeStamperCertificate -or $sig.SignerCertificate.Subject -cne $Publisher) { throw 'Executable publisher or timestamp mismatch.' }
}
function Assert-Render([string]$Path,[string]$Output) {
    Invoke-Checked $Path @('--render-ppm',$Output) 'Native offscreen rendering failed.'
    & python (Join-Path $PSScriptRoot 'verify_ppm.py') $Output
    if ($LASTEXITCODE -ne 0) { throw 'Invalid rendered framebuffer.' }
}
function Get-ArchiveIdentity([string]$Tag) { return "https://github.com/SpaceCorps/space-browser/.github/workflows/release-build.yml@refs/tags/$Tag" }
function Assert-UnsignedAttestation([string]$Archive,[string]$Tag,[string]$Commit,[string]$Sha256) {
    Assert-ReleaseIdentity $Tag $Commit $Sha256
    if ((Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant() -cne $Sha256) { throw 'Unsigned build archive hash mismatch.' }
    Invoke-Checked 'gh' @('attestation','verify',$Archive,'--repo','SpaceCorps/space-browser','--cert-identity',(Get-ArchiveIdentity $Tag),'--source-digest',$Commit) 'Official unsigned build attestation verification failed.'
}
# Windows official package activation (AUMID) is distinct from executing a file path.
# This interop is compiled on demand; only the disposable hosted InstallSmoke path invokes COM.
function Initialize-ActivationInterop {
    if ('SpaceBrowserRelease.Activation' -as [type]) { return }
    Add-Type -Path (Join-Path $PSScriptRoot 'PackageActivation.cs')
}
function Assert-RegisteredActivation([string]$Family,[string]$Output) {
    if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows') { throw 'Packaged activation smoke permitted only on disposable hosted Windows CI.' }
    if ($Family -notmatch '^SpaceCorps\.SpaceBrowser_[a-z0-9]+$' -or $Output.Contains('"') -or (Test-Path -LiteralPath $Output)) { throw 'Unexpected app family or activation output.' }
    $aumid="$Family!Browser"
    if (@(Get-StartApps | Where-Object { $_.AppID -ceq $aumid }).Count -ne 1) { throw 'Windows Start application identity is not registered.' }
    Initialize-ActivationInterop
    $pidActivated=[SpaceBrowserRelease.Activation]::Start($aumid, ('--render-ppm "{0}"' -f $Output))
    $process=Get-Process -Id $pidActivated -ErrorAction SilentlyContinue
    if ($process) {
        if (-not $process.WaitForExit(30000)) { throw 'Registered app activation did not exit in time.' }
        if ($process.ExitCode -ne 0) { throw 'Registered packaged app reported failure.' }
    }
    # The process may already have exited before Get-Process; require the actual new framebuffer.
    & python (Join-Path $PSScriptRoot 'verify_ppm.py') $Output
    if ($LASTEXITCODE -ne 0) { throw 'Packaged AUMID entrypoint did not render.' }
}
