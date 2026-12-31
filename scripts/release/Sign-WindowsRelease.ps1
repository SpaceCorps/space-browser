[CmdletBinding()]param(
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$Commit,
    [Parameter(Mandatory)][string]$UnsignedArchive,
    [Parameter(Mandatory)][string]$UnsignedSha256,
    [Parameter(Mandatory)][string]$Publisher,
    [Parameter(Mandatory)][string]$SigningDlib,
    [Parameter(Mandatory)][string]$SigningMetadata,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$SignTool='', [string]$MakeAppx=''
)
# Run only by the authorized signing operator on the existing Azure Artifact Signing host.
# Never copy or read metadata contents, credentials, private keys or certificate stores.
. (Join-Path $PSScriptRoot 'WindowsReleaseCommon.ps1')
Assert-ReleaseIdentity $Tag $Commit $UnsignedSha256
if ($env:OS -ne 'Windows_NT') { throw 'Windows signing host required.' }
if ([string]::IsNullOrWhiteSpace($Publisher)) { throw 'Expected public publisher subject required.' }
$SignTool=Get-SdkTool 'signtool.exe' $SignTool
$MakeAppx=Get-SdkTool 'makeappx.exe' $MakeAppx
$UnsignedArchive=(Get-Item -LiteralPath $UnsignedArchive).FullName
$SigningDlib=(Get-Item -LiteralPath $SigningDlib).FullName
$SigningMetadata=(Get-Item -LiteralPath $SigningMetadata).FullName
if ([IO.Path]::GetFileName($SigningDlib) -ine 'Azure.CodeSigning.Dlib.dll' -or -not (Test-Path -LiteralPath $SigningMetadata -PathType Leaf)) { throw 'Existing authorized Artifact Signing SDK and metadata are required.' }
Assert-UnsignedAttestation $UnsignedArchive $Tag $Commit $UnsignedSha256
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Use a new empty staging path; existing release files are never overwritten.' }
$OutputDirectory=(New-Item -ItemType Directory -Path $OutputDirectory).FullName
$stage=Join-Path $OutputDirectory 'work';$null=New-Item -ItemType Directory -Path $stage
$final=Join-Path $OutputDirectory 'final';$null=New-Item -ItemType Directory -Path $final
$unsigned=Join-Path $stage 'unsigned'
Invoke-Support @('extract-unsigned','--tag',$Tag,'--commit',$Commit,'--archive',$UnsignedArchive,'--sha256',$UnsignedSha256,'--out',$unsigned)
$exe=Join-Path $unsigned 'space-browser.exe'
Assert-ExeVersion $exe $Tag $Commit
function Sign-Exact([string]$Path) {
    # Existing Azure Artifact Signing Public Trust profile; RFC3161 timestamp, no self-signed fallback.
    Invoke-Checked $SignTool @('sign','/fd','SHA256','/tr','https://timestamp.acs.microsoft.com','/td','SHA256','/dlib',$SigningDlib,'/dmdf',$SigningMetadata,$Path) 'Artifact Signing failed. Do not distribute unsigned files.'
}
Sign-Exact $exe
Assert-ExePublisher $exe $SignTool $Publisher
Assert-ExeVersion $exe $Tag $Commit
$portable=Join-Path $final "space-browser-$Tag-windows-x64.zip"
$msix=Join-Path $final "space-browser-$Tag-windows-x64.msix"
$package=Join-Path $stage 'package'
Invoke-Support @('assemble-signed','--tag',$Tag,'--commit',$Commit,'--unsigned',$UnsignedArchive,'--unsigned-sha256',$UnsignedSha256,'--signed-exe',$exe,'--publisher',$Publisher,'--portable',$portable,'--msix-dir',$package)
Invoke-Checked $MakeAppx @('pack','/d',$package,'/p',$msix,'/h','SHA256') 'Native MSIX packaging failed.'
Sign-Exact $msix
Assert-Signature $msix $SignTool
Invoke-Support @('preflight-msix','--archive',$msix)
$unpacked=Join-Path $stage 'msix-verified'
Invoke-Checked $MakeAppx @('unpack','/p',$msix,'/d',$unpacked) 'Native MSIX verification unpack failed.'
$extracted=Join-Path $stage 'portable-verified'
Invoke-Support @('verify-final','--tag',$Tag,'--commit',$Commit,'--unsigned',$UnsignedArchive,'--unsigned-sha256',$UnsignedSha256,'--portable',$portable,'--publisher',$Publisher,'--msix-dir',$unpacked,'--extract',$extracted)
Assert-ExePublisher (Join-Path $extracted 'space-browser.exe') $SignTool $Publisher
Assert-Render (Join-Path $extracted 'space-browser.exe') (Join-Path $stage 'render.ppm')
Invoke-Support @('manifest','--tag',$Tag,'--directory',$final,'--out',(Join-Path $final 'SHA256SUMS'))
Write-Output 'Signed EXE and package passed native verification; final/ contains two candidate assets and local SHA256SUMS. No release uploaded or published.'
Write-Output ('Manifest SHA-256: ' + (Get-FileHash -LiteralPath (Join-Path $final 'SHA256SUMS') -Algorithm SHA256).Hash.ToLowerInvariant())
