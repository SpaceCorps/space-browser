# Pure fixture metadata regression: no download, execution, signing or install.
param([string]$Tag="")
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'WindowsReleaseCommon.ps1')
if($null -ne (Get-PreviousSetupFixture 'v0.1.0')){throw 'First release must be a clean install.'}
$old=Get-PreviousSetupFixture 'v0.1.1'
if($old.Tag -cne 'v0.1.0' -or $old.Version -cne '0.1.0' -or $old.Commit -cne '227ca89ec322cfc851cdb6e28ab0ede67ddb6e2f' -or $old.SetupSha256 -cne 'd56daf2b4c0d6bec7abcc684f1d90352a6e0bc1a67b5b297ec4077d7e06133ff' -or $old.ExeSha256 -cne 'a32dd964e542af168df5df3d612eeb2c6bc9b315698f61089630aab8dde23ca8' -or $old.ExpectedRunningLock){throw 'Historical fixture changed.'}
$next=Get-PreviousSetupFixture 'v0.1.2'
if($next.Tag -cne 'v0.1.1' -or $next.Version -cne '0.1.1' -or $next.Commit -cne '3796933d3336aaa9d9a4847a4fcac4707737e538' -or $next.SetupSha256 -cne '976d71e8c438ff40967a7285db93408ca16e66817de0a21d99abad5815585d9e' -or $next.ExeSha256 -cne '189ce44313ae2ad4749c9aee427e467cad056564e031c4a76a853b38f4e05841' -or -not $next.ExpectedRunningLock){throw 'Exact v0.1.1 predecessor fixture mismatch.'}
foreach($unknown in @('v0.1.3','v0.1.2-rc','V0.1.2','main')){
    $refused=$false
    try{Get-PreviousSetupFixture $unknown | Out-Null}catch{$refused=$true}
    if(-not $refused){throw 'Unreviewed release tag must fail closed.'}
}
if($Tag){Get-PreviousSetupFixture $Tag | Out-Null}
'Exact predecessor mapping and unknown-tag refusal verified; no candidate execution.'
