# Package-only signer using the existing authorized normal Azure Artifact Signing profile.
# It deliberately does not modify, source, or bypass the official PE-only signing helper.
[CmdletBinding()]param(
  [Parameter(Mandatory)][string]$ReleaseSourceDirectory,[Parameter(Mandatory)][string]$Tag,[Parameter(Mandatory)][string]$Commit,
  [Parameter(Mandatory)][string]$UnsignedArchive,[Parameter(Mandatory)][string]$UnsignedSha256,
  [Parameter(Mandatory)][string]$SignedPortable,[Parameter(Mandatory)][string]$UnsignedMsix,
  [Parameter(Mandatory)][string]$Publisher,[Parameter(Mandatory)][string]$VerificationDirectory,
  [Parameter(Mandatory)][string]$SigningConfigPath,[Parameter(Mandatory)][string]$ApprovedConfigSha256, [switch]$ApprovedExactCandidate
)
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if(-not $ApprovedExactCandidate -or $env:OS -ne 'Windows_NT'){throw 'Explicit approved exact Windows release candidate required.'}
if($env:SPACECORPS_CODESIGN_TEST -eq '1'){throw 'Test signing is not authorized.'}
if($ApprovedConfigSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Exact previously approved profile fingerprint required.'}
if($Tag -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or $Commit -cnotmatch '^[0-9a-f]{40}$' -or $UnsignedSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Exact immutable release identity required.'}
$source=(Get-Item -LiteralPath $ReleaseSourceDirectory -ErrorAction Stop).FullName
if((git -C $source rev-parse HEAD).Trim() -cne $Commit -or (git -C $source rev-parse "$Tag^{commit}").Trim() -cne $Commit -or @(git -C $source status --porcelain --untracked-files=no).Count -ne 0){throw 'Reviewed tagged release source must remain clean and exact.'}
if((git -C $source remote get-url origin).Trim() -cne 'https://github.com/SpaceCorps/space-browser.git'){throw 'Expected official Space Browser release repository.'}
# All provenance/package verification helpers are loaded from the exact immutable release tag, not this adapter branch.
. (Join-Path $source 'scripts\release\WindowsReleaseCommon.ps1')
. (Join-Path $PSScriptRoot 'TrustedSigningConfig.ps1')
$UnsignedArchive=(Get-Item -LiteralPath $UnsignedArchive -ErrorAction Stop).FullName
$SignedPortable=(Get-Item -LiteralPath $SignedPortable -ErrorAction Stop).FullName
$UnsignedMsix=(Get-Item -LiteralPath $UnsignedMsix -ErrorAction Stop).FullName
if([IO.Path]::GetFileName($SignedPortable) -cne "space-browser-$Tag-windows-x64.zip" -or [IO.Path]::GetFileName($UnsignedMsix) -cne "space-browser-$Tag-windows-x64.msix"){throw 'Only the exact release package and portable asset are eligible.'}
if(Test-Path -LiteralPath $VerificationDirectory){throw 'Fresh isolated verification directory required.'}
$VerificationDirectory=(New-Item -ItemType Directory -Path $VerificationDirectory).FullName
Assert-UnsignedAttestation $UnsignedArchive $Tag $Commit $UnsignedSha256
$signTool=Get-SdkTool 'signtool.exe' ''; $makeAppx=Get-SdkTool 'makeappx.exe' ''
Assert-TrustedMicrosoftBinary $signTool
Assert-TrustedMicrosoftBinary $makeAppx
# Before touching any signer configuration: verify actual unsigned package inventory, manifest publisher,
# SHA256 block map, exact signed PE and docs from the attested build. No candidate process is executed.
& python (Join-Path $PSScriptRoot 'verify_unsigned_msix.py') --package $UnsignedMsix --tag $Tag --publisher $Publisher
if($LASTEXITCODE -ne 0){throw 'Unsigned package preflight failed.'}
$before=Join-Path $VerificationDirectory 'before-signing'
Invoke-Checked $makeAppx @('unpack','/p',$UnsignedMsix,'/d',$before) 'Native unsigned package unpack refused.'
$portableBefore=Join-Path $VerificationDirectory 'portable-before'
Invoke-Support @('verify-final','--tag',$Tag,'--commit',$Commit,'--unsigned',$UnsignedArchive,'--unsigned-sha256',$UnsignedSha256,'--portable',$SignedPortable,'--publisher',$Publisher,'--msix-dir',$before,'--extract',$portableBefore)
Assert-ExePublisher (Join-Path $portableBefore 'space-browser.exe') $signTool $Publisher
$packageBefore=(Get-FileHash -LiteralPath $UnsignedMsix -Algorithm SHA256).Hash
$portableBeforeHash=(Get-FileHash -LiteralPath $SignedPortable -Algorithm SHA256).Hash
# Use only the previously authorized existing profile, after all exact artifact checks passed.
$profile=Read-ApprovedSigningConfig (Get-ApprovedSigningConfigPath $SigningConfigPath) $ApprovedConfigSha256
Assert-ApprovedPublicPublisher $profile $Publisher
$dlib=Get-ApprovedSigningDlib $profile
if($profile.ContainsKey('signtool')){$signTool=Get-SdkTool 'signtool.exe' $profile['signtool']}
Assert-TrustedMicrosoftBinary $signTool
Assert-ExistingAzureCliSession $profile
$metadataDir=New-PrivateSigningDirectory
$metadata=$null
try {
    $metadata=New-ApprovedArtifactMetadata $profile $metadataDir
    if((Get-FileHash -LiteralPath $UnsignedMsix -Algorithm SHA256).Hash -cne $packageBefore -or (Get-FileHash -LiteralPath $SignedPortable -Algorithm SHA256).Hash -cne $portableBeforeHash){throw 'Verified release inputs changed before signing.'}
    # Exactly one signing request for the already validated Windows package, using the existing profile.
    # Do NOT invoke this for a PE or arbitrary file, and do not fall back to another signer.
    Invoke-ApprovedPackageSigner $signTool @('sign','/debug','/fd','SHA256','/tr','https://timestamp.acs.microsoft.com','/td','SHA256','/dlib',$dlib,'/dmdf',$metadata,$UnsignedMsix)
} finally { Remove-PrivateSigningDirectory $metadataDir $metadata }
# After native signing, verify public trust/timestamp and actual exact package certificate publisher.
Assert-Signature $UnsignedMsix $signTool
$packageSignature=Get-AuthenticodeSignature -LiteralPath $UnsignedMsix
if($packageSignature.Status -ne 'Valid' -or $null -eq $packageSignature.SignerCertificate -or $null -eq $packageSignature.TimeStamperCertificate -or $packageSignature.SignerCertificate.Subject -cne $Publisher){throw 'Signed MSIX actual publisher/timestamp verification unavailable or mismatched; do not distribute.'}
Invoke-Support @('preflight-msix','--archive',$UnsignedMsix)
$after=Join-Path $VerificationDirectory 'after-signing'
Invoke-Checked $makeAppx @('unpack','/p',$UnsignedMsix,'/d',$after) 'Native signed package unpack refused.'
$portableAfter=Join-Path $VerificationDirectory 'portable-after'
Invoke-Support @('verify-final','--tag',$Tag,'--commit',$Commit,'--unsigned',$UnsignedArchive,'--unsigned-sha256',$UnsignedSha256,'--portable',$SignedPortable,'--publisher',$Publisher,'--msix-dir',$after,'--extract',$portableAfter)
Assert-ExePublisher (Join-Path $portableAfter 'space-browser.exe') $signTool $Publisher
if((Get-FileHash -LiteralPath $SignedPortable -Algorithm SHA256).Hash -cne $portableBeforeHash){throw 'Signed portable asset changed during package signing.'}
Write-Output 'Exact attested MSIX signed once and verified with actual public publisher, timestamp, identity and unchanged signed PE/notices. No candidate executed, local installation, upload or publication.'
