# Shared verification primitives. No signing credentials, no certificate stores modified.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$script:Support = Join-Path $PSScriptRoot 'release_support.py'
function Assert-ReleaseIdentity([string]$Tag,[string]$Commit,[string]$Sha256) {
    if ($Tag -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or $Commit -cnotmatch '^[0-9a-f]{40}$' -or $Sha256 -cnotmatch '^[0-9a-f]{64}$') { throw 'Expected an exact release tag, commit and SHA-256.' }
}
# Exact immutable prior signed Setup/app identity. Every future release must
# explicitly add its audited predecessor; never silently skip the upgrade gate.
function Get-PreviousSetupFixture([string]$Tag) {
    switch -CaseSensitive ($Tag) {
        'v0.1.0' { return $null }
        'v0.1.1' {
            return @{
                Tag='v0.1.0'; Version='0.1.0'; Commit='227ca89ec322cfc851cdb6e28ab0ede67ddb6e2f'
                SetupSha256='d56daf2b4c0d6bec7abcc684f1d90352a6e0bc1a67b5b297ec4077d7e06133ff'
                ExeSha256='a32dd964e542af168df5df3d612eeb2c6bc9b315698f61089630aab8dde23ca8'
                ExpectedRunningLock=$false
            }
        }
        'v0.1.2' {
            return @{
                Tag='v0.1.1'; Version='0.1.1'; Commit='3796933d3336aaa9d9a4847a4fcac4707737e538'
                SetupSha256='976d71e8c438ff40967a7285db93408ca16e66817de0a21d99abad5815585d9e'
                ExeSha256='189ce44313ae2ad4749c9aee427e467cad056564e031c4a76a853b38f4e05841'
                ExpectedRunningLock=$true
            }
        }
        default { throw 'No reviewed previous signed Setup fixture for this release.' }
    }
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
function Invoke-CleanCandidate([string]$Executable,[string[]]$Arguments,[int]$TimeoutMs=30000) {
    if (-not ('SpaceBrowserRelease.CandidateProcess' -as [type])) { Add-Type -Path (Join-Path $PSScriptRoot 'CandidateProcess.cs') }
    $path=(Get-Item -LiteralPath $Executable -ErrorAction Stop).FullName
    $windows=[Environment]::GetFolderPath([Environment+SpecialFolder]::Windows)
    if ([string]::IsNullOrWhiteSpace($windows)) { throw 'Windows system root unavailable.' }
    $temp=(New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ('space-browser-candidate-'+[guid]::NewGuid().ToString('N')))).FullName
    $result=[SpaceBrowserRelease.CandidateProcess]::Run($path,$Arguments,$windows,$temp,$TimeoutMs)
    if($result.Overflow) { throw 'Candidate output exceeded limit.' }
    return $result
}
function Assert-ExeVersion([string]$Path,[string]$Tag,[string]$Commit) {
    $expected='space-browser {0} ({1})' -f $Tag.Substring(1),$Commit.Substring(0,12)
    $result=Invoke-CleanCandidate $Path @('--version')
    if ($result.ExitCode -ne 0 -or $result.Output.Trim() -cne $expected) { throw 'Packaged executable version/commit mismatch.' }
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
    $result=Invoke-CleanCandidate $Path @('--render-ppm',$Output)
    if ($result.ExitCode -ne 0) { throw 'Native offscreen rendering failed.' }
    & python (Join-Path $PSScriptRoot 'verify_ppm.py') $Output
    if ($LASTEXITCODE -ne 0) { throw 'Invalid rendered framebuffer.' }
}
function Get-ArchiveIdentity([string]$Tag) { return "https://github.com/SpaceCorps/space-browser/.github/workflows/release-build.yml@refs/tags/$Tag" }
function Assert-UnsignedAttestation([string]$Archive,[string]$Tag,[string]$Commit,[string]$Sha256,[string]$Bundle='', [string]$TrustedRoot='') {
    Assert-ReleaseIdentity $Tag $Commit $Sha256
    if ((Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant() -cne $Sha256) { throw 'Unsigned build archive hash mismatch.' }
    if ([bool]$Bundle -ne [bool]$TrustedRoot) { throw 'Offline verification requires both public bundle and trusted root.' }
    $arguments=@('attestation','verify',$Archive,'--repo','SpaceCorps/space-browser','--cert-identity',(Get-ArchiveIdentity $Tag),'--cert-oidc-issuer','https://token.actions.githubusercontent.com','--source-digest',$Commit,'--deny-self-hosted-runners')
    if($Bundle) { $arguments+=@('--bundle',(Get-Item -LiteralPath $Bundle -ErrorAction Stop).FullName,'--custom-trusted-root',(Get-Item -LiteralPath $TrustedRoot -ErrorAction Stop).FullName) }
    Invoke-Checked 'gh' $arguments 'Official unsigned build attestation verification failed.'
}
# Windows official package activation (AUMID) is distinct from executing a file path.
# This interop is compiled on demand; only the disposable hosted InstallSmoke path invokes COM.
function Assert-RegisteredActivation([string]$Family,[string]$Output) {
    if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows') { throw 'Packaged activation smoke permitted only on disposable hosted Windows CI.' }
    if ($Family -notmatch '^SpaceCorps\.SpaceBrowser_[a-z0-9]+$' -or $Output.Contains('"') -or (Test-Path -LiteralPath $Output)) { throw 'Unexpected app family or activation output.' }
    $aumid="$Family!Browser"
    if (@(Get-StartApps | Where-Object { $_.AppID -ceq $aumid }).Count -ne 1) { throw 'Windows Start application identity is not registered.' }
    # The activation broker itself receives the clean candidate environment. The OS may also
    # supply ordinary desktop user environment through its broker: CI is disposable, no API token in this step.
    $pwsh=(Get-Process -Id $PID -ErrorAction Stop).Path
    $result=Invoke-CleanCandidate $pwsh @('-NoLogo','-NoProfile','-NonInteractive','-File',(Join-Path $PSScriptRoot 'Activate-Package.ps1'),'-Aumid',$aumid,'-Output',$Output) 45000
    if ($result.ExitCode -ne 0) { throw 'Registered packaged app activation failed.' }
    & python (Join-Path $PSScriptRoot 'verify_ppm.py') $Output
    if ($LASTEXITCODE -ne 0) { throw 'Packaged AUMID entrypoint did not render.' }
}
