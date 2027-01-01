[CmdletBinding()]param(
 [Parameter(Mandatory)][string]$Tag,[Parameter(Mandatory)][string]$Commit,
 [Parameter(Mandatory)][string]$ReleaseSourceDirectory,[Parameter(Mandatory)][string]$UnsignedArchive,
 [Parameter(Mandatory)][string]$UnsignedSha256,[Parameter(Mandatory)][string]$Publisher,
 [Parameter(Mandatory)][string]$AssetDirectory,[Parameter(Mandatory)][string]$ManifestSha256,
 [Parameter(Mandatory)][string]$WorkDirectory,[Parameter(Mandatory)][string]$AttestationBundle,
 [Parameter(Mandatory)][string]$TrustedRoot,[Parameter(Mandatory)][string]$SignedUninstallerSha256, [string]$PreviousSetup=''
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:RUNNER_OS -cne 'Windows' -or $env:GH_TOKEN -or $env:GITHUB_TOKEN){throw 'Installer verification only on clean hosted Windows without API token.'}
if((git -C $ReleaseSourceDirectory rev-parse HEAD).Trim() -cne $Commit){throw 'Exact released source required.'}
. (Join-Path $ReleaseSourceDirectory 'scripts/release/WindowsReleaseCommon.ps1')
Assert-ReleaseIdentity $Tag $Commit $UnsignedSha256
$previousFixture=Get-PreviousSetupFixture $Tag
if($ManifestSha256 -cnotmatch '^[0-9a-f]{64}$' -or $SignedUninstallerSha256 -cnotmatch '^[0-9a-f]{64}$' -or (Test-Path -LiteralPath $WorkDirectory)){throw 'Invalid immutable identity or work directory.'}
$WorkDirectory=(New-Item -ItemType Directory -Path $WorkDirectory).FullName
Assert-UnsignedAttestation $UnsignedArchive $Tag $Commit $UnsignedSha256 $AttestationBundle $TrustedRoot
$portable=Join-Path $AssetDirectory "space-browser-$Tag-windows-x64.zip"
$setup=Join-Path $AssetDirectory "space-browser-$Tag-windows-x64-setup.exe"
$signTool=Get-SdkTool 'signtool.exe' ''
$sig=Get-AuthenticodeSignature -LiteralPath $signTool
if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -cne 'Microsoft Corporation'){throw 'Official SignTool verification refused.'}
Assert-ExePublisher $setup $signTool $Publisher
& python (Join-Path $PSScriptRoot 'setup_support.py') manifest --tag $Tag --assets $AssetDirectory --out (Join-Path $WorkDirectory 'SHA256SUMS') --expected $ManifestSha256
if($LASTEXITCODE -ne 0){throw 'Final exact asset manifest refused.'}
$install=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Space Browser'
$registry='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SpaceCorps.SpaceBrowser'
$shortcut=Join-Path ([Environment]::GetFolderPath('Programs')) 'Space Browser.lnk'
foreach($p in @($install,$registry,$shortcut)){if(Test-Path -LiteralPath $p){throw 'Disposable runner already has same app; refusing modification.'}}
# All portable documents and canonical PE must match before executing the installer.
$compilerLicenseFixture=Join-Path $WorkDirectory 'portable-verification'
$env:SB_EXACT_ARCHIVE=$UnsignedArchive;$env:SB_EXACT_TAG=$Tag;$env:SB_EXACT_COMMIT=$Commit;$env:SB_EXACT_SHA=$UnsignedSha256;$env:SB_EXACT_PORTABLE=$portable;$env:SB_EXACT_PUBLISHER=$Publisher;$env:SB_SOURCE=$ReleaseSourceDirectory;$env:SB_PORTABLE_VERIFICATION=$compilerLicenseFixture
@"
import os,sys,pathlib
sys.path.insert(0,str(pathlib.Path(os.environ['SB_SOURCE'])/'scripts/release'))
import release_support as s
d=s.verify_signed(pathlib.Path(os.environ['SB_EXACT_PORTABLE']),pathlib.Path(os.environ['SB_EXACT_ARCHIVE']),os.environ['SB_EXACT_TAG'],os.environ['SB_EXACT_COMMIT'],os.environ['SB_EXACT_SHA'],os.environ['SB_EXACT_PUBLISHER'])
s.write_files(pathlib.Path(os.environ['SB_PORTABLE_VERIFICATION']),d)
"@ | python -B -
if($LASTEXITCODE -ne 0){throw 'Canonical portable verification refused.'}
$portableExe=Join-Path $compilerLicenseFixture 'space-browser.exe'
Assert-ExePublisher $portableExe $signTool $Publisher
Assert-ExeVersion $portableExe $Tag $Commit
Assert-Render $portableExe (Join-Path $WorkDirectory 'portable.ppm')
$profileCanary=$null
if($previousFixture){
    if(-not $PreviousSetup -or (Get-FileHash -LiteralPath $PreviousSetup -Algorithm SHA256).Hash.ToLowerInvariant() -cne $previousFixture.SetupSha256){throw 'Exact publicly released prior upgrade fixture required.'}
    Assert-ExePublisher $PreviousSetup $signTool $Publisher
    $oldResult=Invoke-CleanCandidate $PreviousSetup @('/S') 120000
    if($oldResult.ExitCode -ne 0){throw 'Previous signed release fixture install failed.'}
    $oldExe=Join-Path $install 'space-browser.exe'
    $oldEntry=Get-ItemProperty -LiteralPath $registry
    if($oldEntry.InstallLocation -cne $install -or $oldEntry.DisplayVersion -cne $previousFixture.Version -or (Get-FileHash -LiteralPath $oldExe -Algorithm SHA256).Hash.ToLowerInvariant() -cne $previousFixture.ExeSha256){throw 'Exact previous application identity mismatch.'}
    Assert-ExePublisher $oldExe $signTool $Publisher
    Assert-ExeVersion $oldExe $previousFixture.Tag $previousFixture.Commit
    if($previousFixture.ExpectedRunningLock){
        $oldChannel=Invoke-CleanCandidate $oldExe @('--update-channel')
        if($oldChannel.ExitCode -ne 0 -or $oldChannel.Output.Trim() -cne 'developer-preview'){throw 'Exact previous installed preview updater identity mismatch.'}
    }
    # Owned user data outside installed payload must remain across upgrade and uninstall.
    $profileDir=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'SpaceCorps/SpaceBrowser'
    [void](New-Item -ItemType Directory -Path $profileDir -Force)
    $profileInfo=Get-Item -LiteralPath $profileDir -Force
    if(-not $profileInfo.PSIsContainer -or ($profileInfo.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Previous owned profile must be an ordinary directory.'}
    $profileCanary=Join-Path $profileDir ('hosted-upgrade-canary-'+[guid]::NewGuid().ToString('N'))
    [IO.File]::WriteAllText($profileCanary,'preserve-profile')
    $unknown=Join-Path $install 'hosted-owned-canary.txt'
    [IO.File]::WriteAllText($unknown,'preserve-existing')
    $rejected=Invoke-CleanCandidate $setup @('/S') 120000
    if($rejected.ExitCode -eq 0 -or (Get-Content -Raw -LiteralPath $unknown) -cne 'preserve-existing' -or (Get-ItemProperty -LiteralPath $registry).DisplayVersion -cne $previousFixture.Version -or (Get-FileHash -LiteralPath $oldExe -Algorithm SHA256).Hash.ToLowerInvariant() -cne $previousFixture.ExeSha256){throw 'Upgrade failed to preserve unknown file/previous owned registration.'}
    [IO.File]::Delete($unknown)
    # Model a second updater-enabled browser's real shared read handle; installer
    # must refuse replacement rather than close or overwrite another instance.
    $lockDir=Join-Path $profileDir 'updates'
    [void](New-Item -ItemType Directory -Path $lockDir -Force)
    $lockDirInfo=Get-Item -LiteralPath $lockDir -Force
    if(-not $lockDirInfo.PSIsContainer -or ($lockDirInfo.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Previous update state must be an ordinary directory.'}
    $lockPath=Join-Path $lockDir 'running.lock'
    if($previousFixture.ExpectedRunningLock){
        # The prior v0.1.1 Setup already creates this persistent empty file.
        # Do not recreate, delete, truncate or follow a reparse point.
        $lockInfo=Get-Item -LiteralPath $lockPath -Force
        if($lockInfo.PSIsContainer -or ($lockInfo.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $lockInfo.Length -ne 0){throw 'Exact prior persistent running lock is not an ordinary empty file.'}
    }else{
        if(Test-Path -LiteralPath $lockPath){throw 'Expected fresh test run lock.'}
        $createdLock=[IO.File]::Open($lockPath,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
        $createdLock.Dispose()
    }
    $held=[IO.File]::Open($lockPath,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try{
       $locked=Invoke-CleanCandidate $setup @('/S') 120000
       if($locked.ExitCode -eq 0 -or (Get-ItemProperty -LiteralPath $registry).DisplayVersion -cne $previousFixture.Version -or (Get-FileHash -LiteralPath $oldExe -Algorithm SHA256).Hash.ToLowerInvariant() -cne $previousFixture.ExeSha256){throw 'Upgrade failed to respect shared running lock.'}
    }finally{$held.Dispose()}
    "Actual signed $($previousFixture.Tag) installed; unsafe upgrade refused and old binary, registry, user file and shared running lock preserved."
}
$result=Invoke-CleanCandidate $setup @('/S') 120000
if($result.ExitCode -ne 0){throw 'Installer exited unsuccessfully.'}
$exe=Join-Path $install 'space-browser.exe';$uninstaller=Join-Path $install 'uninstall.exe'
$entry=Get-ItemProperty -LiteralPath $registry
if($entry.InstallLocation -cne $install -or $entry.DisplayVersion -cne $Tag.Substring(1) -or $entry.UninstallString -cne ('"'+$uninstaller+'"')){throw 'Registered app identity mismatch.'}
$shell=New-Object -ComObject WScript.Shell
$link=$shell.CreateShortcut($shortcut)
if($link.TargetPath -cne $exe -or $link.Arguments){throw 'Registered Start menu target mismatch.'}
& python (Join-Path $PSScriptRoot 'setup_support.py') installed --source $ReleaseSourceDirectory --archive $UnsignedArchive --tag $Tag --commit $Commit --sha $UnsignedSha256 --portable $portable --publisher $Publisher --install $install
if($LASTEXITCODE -ne 0){throw 'Installed payload differs from attested browser.'}
Assert-ExePublisher $exe $signTool $Publisher
Assert-ExePublisher $uninstaller $signTool $Publisher
if((Get-FileHash -LiteralPath $uninstaller -Algorithm SHA256).Hash.ToLowerInvariant() -cne $SignedUninstallerSha256){throw 'Installed signed uninstaller differs from approved exact binary.'}
if($profileCanary -and ((Get-Content -Raw -LiteralPath $profileCanary) -cne 'preserve-profile' -or (Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs/Space Browser.previous')) -or (Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs/Space Browser.next')))){throw 'Upgrade profile or backup cleanup failed.'}
Assert-ExeVersion $exe $Tag $Commit
Assert-Render $exe (Join-Path $WorkDirectory 'installed.ppm')
$result=Invoke-CleanCandidate $link.TargetPath @('--smoke') 60000
if($result.ExitCode -ne 0){throw 'Installed native GUI smoke failed.'}
$result=Invoke-CleanCandidate $uninstaller @('/S') 120000
if($result.ExitCode -ne 0){throw 'Uninstaller exited unsuccessfully.'}
$deadline=[DateTime]::UtcNow.AddSeconds(45)
while(([DateTime]::UtcNow -lt $deadline) -and ((Test-Path -LiteralPath $install) -or (Test-Path -LiteralPath $registry) -or (Test-Path -LiteralPath $shortcut))){Start-Sleep -Milliseconds 500}
foreach($p in @($install,$registry,$shortcut)){if(Test-Path -LiteralPath $p){throw 'Exact app did not uninstall cleanly.'}}
if($profileCanary){
 if((Get-Content -Raw -LiteralPath $profileCanary) -cne 'preserve-profile'){throw 'Uninstaller modified user profile.'}
 [IO.File]::Delete($profileCanary)
 "Actual previous signed $($previousFixture.Tag) to $Tag upgrade, profile preservation and exact uninstall passed."
}
'Per-user signed Setup installed exact attested payload; registration, native GUI launch, signed uninstaller and removal verified on clean hosted Windows.'
