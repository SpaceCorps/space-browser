[CmdletBinding()]param(
 [Parameter(Mandatory)][ValidateSet('ExportUninstaller','AssembleSetup')][string]$Phase,
 [Parameter(Mandatory)][string]$ReleaseSourceDirectory,[Parameter(Mandatory)][string]$RecipeCommit,
 [Parameter(Mandatory)][string]$Tag,[Parameter(Mandatory)][string]$Commit,
 [Parameter(Mandatory)][string]$UnsignedArchive,[Parameter(Mandatory)][string]$UnsignedSha256,
 [Parameter(Mandatory)][string]$SignedPortable,[Parameter(Mandatory)][string]$Publisher,
 [Parameter(Mandatory)][string]$CompilerArchive,[Parameter(Mandatory)][string]$WorkDirectory,
 [string]$UnsignedUninstaller='', [string]$SignedUninstaller='', [string]$UnsignedUninstallerSha256=''
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$recipe=(Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
if((git -C $recipe remote get-url origin).Trim() -cne 'https://github.com/SpaceCorps/space-browser.git' -or (git -C $ReleaseSourceDirectory remote get-url origin).Trim() -cne 'https://github.com/SpaceCorps/space-browser.git'){throw 'Exact official repository required.'}
if($RecipeCommit -cnotmatch '^[0-9a-f]{40}$' -or (git -C $recipe rev-parse HEAD).Trim() -cne $RecipeCommit -or @(git -C $recipe status --porcelain --untracked-files=no).Count){throw 'Exact reviewed clean recipe commit required.'}
if((git -C $ReleaseSourceDirectory rev-parse HEAD).Trim() -cne $Commit -or (git -C $ReleaseSourceDirectory rev-parse "$Tag^{commit}").Trim() -cne $Commit -or @(git -C $ReleaseSourceDirectory status --porcelain --untracked-files=no).Count){throw 'Exact reviewed clean tagged source required.'}
if(Test-Path -LiteralPath $WorkDirectory){throw 'Fresh isolated build directory required.'}
$WorkDirectory=(New-Item -ItemType Directory -Path $WorkDirectory).FullName
. (Join-Path $ReleaseSourceDirectory 'scripts/release/WindowsReleaseCommon.ps1')
Assert-ReleaseIdentity $Tag $Commit $UnsignedSha256
Assert-UnsignedAttestation $UnsignedArchive $Tag $Commit $UnsignedSha256
$signTool=Get-SdkTool 'signtool.exe' ''
$sig=Get-AuthenticodeSignature -LiteralPath $signTool
if($sig.Status -ne 'Valid' -or $sig.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -cne 'Microsoft Corporation'){throw 'Official SignTool verification refused.'}
$compiler=Join-Path $WorkDirectory 'compiler'
$work=Join-Path $WorkDirectory 'work'
$support=Join-Path $PSScriptRoot 'setup_support.py'
& python $support compiler --archive $CompilerArchive --out $compiler
if($LASTEXITCODE -ne 0){throw 'Exact official compiler refused.'}
& python $support stage --source $ReleaseSourceDirectory --archive $UnsignedArchive --tag $Tag --commit $Commit --sha $UnsignedSha256 --portable $SignedPortable --publisher $Publisher --compiler $compiler --work $work
if($LASTEXITCODE -ne 0){throw 'Canonical browser payload refused.'}
Assert-ExePublisher (Join-Path $work 'payload/space-browser.exe') $signTool $Publisher
$makensis=Join-Path $compiler 'nsis-3.13/makensis.exe'
Push-Location $work
try {
 if($Phase -ceq 'ExportUninstaller'){
   & $makensis /V3 ("/DVERSION="+$Tag.Substring(1)) /DEXPORT_UNINSTALLER setup.nsi
   if($LASTEXITCODE -ne 0){throw 'NSIS uninstaller export compile failed.'}
   $export=Join-Path $work 'uninstall.exe'
   if((Get-AuthenticodeSignature -LiteralPath $export).Status -ne 'NotSigned'){throw 'Expected unsigned uninstaller export.'}
   $candidate=Join-Path $WorkDirectory 'uninstall-unsigned.exe'
   Copy-Item -LiteralPath $export -Destination $candidate
   'Uninstaller export SHA256: '+(Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash
   'Export only: do not execute or distribute either output. Separate mandatory trusted signing required.'
 } else {
   if(-not $UnsignedUninstaller -or -not $SignedUninstaller -or $UnsignedUninstallerSha256 -cnotmatch '^[0-9a-f]{64}$' -or (Get-FileHash -LiteralPath $UnsignedUninstaller -Algorithm SHA256).Hash.ToLowerInvariant() -cne $UnsignedUninstallerSha256){throw 'Exact preapproved unsigned uninstaller digest required.'}
   Assert-ExePublisher $SignedUninstaller $signTool $Publisher
   # Re-export from the same exact recipe, compiler and verified browser payload;
   # compare against the independently approved original unsigned SHA before import.
   & $makensis /V3 ("/DVERSION="+$Tag.Substring(1)) /DEXPORT_UNINSTALLER setup.nsi
   if($LASTEXITCODE -ne 0){throw 'Exact uninstaller export reproduction failed.'}
   $reproduced=Join-Path $work 'uninstall.exe'
   if((Get-FileHash -LiteralPath $reproduced -Algorithm SHA256).Hash.ToLowerInvariant() -cne $UnsignedUninstallerSha256){throw 'Approved uninstaller does not reproduce from this exact recipe.'}
   & python $support verify-nsis-signed --unsigned $UnsignedUninstaller --signed $SignedUninstaller --sha $UnsignedUninstallerSha256
   if($LASTEXITCODE -ne 0){throw 'Signed uninstaller continuity refused.'}
   Copy-Item -LiteralPath $SignedUninstaller -Destination (Join-Path $work 'uninstall.exe') -Force
   & $makensis /V3 ("/DVERSION="+$Tag.Substring(1)) /DIMPORT_SIGNED_UNINSTALLER setup.nsi
   if($LASTEXITCODE -ne 0){throw 'NSIS final setup assembly failed.'}
   $candidate=Join-Path $work 'setup-unsigned.exe'
   if((Get-AuthenticodeSignature -LiteralPath $candidate).Status -ne 'NotSigned'){throw 'Expected unsigned setup candidate.'}
   'Setup unsigned SHA256: '+(Get-FileHash -LiteralPath $candidate -Algorithm SHA256).Hash
   'Final installer requires separate trusted native signature and hosted disposable verification before any publication.'
 }
}finally{Pop-Location}
