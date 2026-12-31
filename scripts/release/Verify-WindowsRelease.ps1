[CmdletBinding()]param(
    [Parameter(Mandatory)][string]$Tag,[Parameter(Mandatory)][string]$Commit,
    [Parameter(Mandatory)][string]$UnsignedArchive,[Parameter(Mandatory)][string]$UnsignedSha256,
    [Parameter(Mandatory)][string]$Publisher,[Parameter(Mandatory)][string]$AssetDirectory,
    [Parameter(Mandatory)][string]$ManifestSha256,[Parameter(Mandatory)][string]$WorkDirectory,
    [string]$SignTool='', [string]$MakeAppx='', [string]$AttestationBundle='', [string]$TrustedRoot='', [switch]$InstallSmoke
)
. (Join-Path $PSScriptRoot 'WindowsReleaseCommon.ps1')
Assert-ReleaseIdentity $Tag $Commit $UnsignedSha256
if ($ManifestSha256 -cnotmatch '^[0-9a-f]{64}$') { throw 'Expected final manifest SHA-256.' }
if ($InstallSmoke -and ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows')) { throw 'Install/uninstall smoke is permitted only on disposable hosted Windows CI, never this desktop.' }
if ([string]::IsNullOrWhiteSpace($Publisher) -or (Test-Path -LiteralPath $WorkDirectory)) { throw 'Expected publisher and new verification directory required.' }
$WorkDirectory=(New-Item -ItemType Directory -Path $WorkDirectory).FullName
$AssetDirectory=(Get-Item -LiteralPath $AssetDirectory).FullName
$UnsignedArchive=(Get-Item -LiteralPath $UnsignedArchive).FullName
$SignTool=Get-SdkTool 'signtool.exe' $SignTool
$MakeAppx=Get-SdkTool 'makeappx.exe' $MakeAppx
if ($InstallSmoke -and (-not $AttestationBundle -or -not $TrustedRoot -or $env:GH_TOKEN -or $env:GITHUB_TOKEN)) { throw 'Hosted candidate verification requires offline public attestation evidence and no GitHub API token.' }
Assert-UnsignedAttestation $UnsignedArchive $Tag $Commit $UnsignedSha256 $AttestationBundle $TrustedRoot
$portable=Join-Path $AssetDirectory "space-browser-$Tag-windows-x64.zip"
$msix=Join-Path $AssetDirectory "space-browser-$Tag-windows-x64.msix"
Invoke-Support @('manifest','--tag',$Tag,'--directory',$AssetDirectory,'--out',(Join-Path $WorkDirectory 'SHA256SUMS'),'--expected-sha256',$ManifestSha256)
Assert-Signature $msix $SignTool
Invoke-Support @('preflight-msix','--archive',$msix)
$package=Join-Path $WorkDirectory 'msix'
Invoke-Checked $MakeAppx @('unpack','/p',$msix,'/d',$package) 'Native package unpack failed.'
$extract=Join-Path $WorkDirectory 'portable'
Invoke-Support @('verify-final','--tag',$Tag,'--commit',$Commit,'--unsigned',$UnsignedArchive,'--unsigned-sha256',$UnsignedSha256,'--portable',$portable,'--publisher',$Publisher,'--msix-dir',$package,'--extract',$extract)
$exe=Join-Path $extract 'space-browser.exe'
Assert-ExePublisher $exe $SignTool $Publisher
Assert-ExeVersion $exe $Tag $Commit
Assert-Render $exe (Join-Path $WorkDirectory 'portable.ppm')
if ($InstallSmoke) {
    $name='SpaceCorps.SpaceBrowser';$expectedVersion=$Tag.Substring(1)+'.0'
    if (@(Get-AppxPackage -Name $name).Count -ne 0) { throw 'Package already present: refuse to modify unrelated installation.' }
    try {
        Add-AppxPackage -Path $msix -ErrorAction Stop
        $installed=@(Get-AppxPackage -Name $name)
        if ($installed.Count -ne 1 -or $installed[0].Publisher -cne $Publisher -or $installed[0].Version.ToString() -cne $expectedVersion -or $installed[0].Architecture.ToString() -ine 'X64') { throw 'Installed package identity mismatch.' }
        $installedExe=Join-Path $installed[0].InstallLocation 'space-browser.exe'
        if ((Get-FileHash -LiteralPath $installedExe -Algorithm SHA256).Hash -cne (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash) { throw 'Installed executable differs from verified release.' }
        Assert-ExePublisher $installedExe $SignTool $Publisher
        Assert-ExeVersion $installedExe $Tag $Commit
        Assert-Render $installedExe (Join-Path $WorkDirectory 'installed.ppm')
        Assert-RegisteredActivation $installed[0].PackageFamilyName (Join-Path $WorkDirectory 'registered-app.ppm')
    } finally {
        # Only the exact package just installed on a clean disposable runner; never all users.
        $candidate=@(Get-AppxPackage -Name $name | Where-Object { $_.Publisher -ceq $Publisher -and $_.Version.ToString() -ceq $expectedVersion })
        if ($candidate.Count -eq 1) { Remove-AppxPackage -Package $candidate[0].PackageFullName -ErrorAction Stop }
        if (@(Get-AppxPackage -Name $name).Count -ne 0) { throw 'Uninstall smoke failed, package remains.' }
    }
    Write-Output 'Clean disposable Windows install, entrypoint/render, and exact uninstall passed.'
}
Write-Output 'Verified exact immutable build, signed installer and portable executable, public publisher, timestamp, checksums and entrypoint. No publication performed.'
