$ErrorActionPreference='Stop'
. "$PSScriptRoot/TrustedSigningConfig.ps1"
function Expect-Failure([scriptblock]$Body) { $failed=$false; try { & $Body | Out-Null } catch { $failed=$true }; if(-not $failed){throw 'Expected synthetic rejection.'} }
$dir=New-PrivateSigningDirectory
$cfg=Join-Path $dir 'fixture.conf'
$metadata=$null
try {
 $valid=@"
backend=azure
required=1
mode=normal
subject=Example Preview Publisher
endpoint=https://example.codesigning.azure.net/
account=fixture-account
profile=fixture-profile
dlib=C:/example/Azure.CodeSigning.Dlib.dll
timestamp_url=https://timestamp.acs.microsoft.com
"@
 [IO.File]::WriteAllText($cfg,$valid)
 $fingerprint=(Get-FileHash -LiteralPath $cfg -Algorithm SHA256).Hash.ToLowerInvariant()
 $p=Read-ApprovedSigningConfig $cfg $fingerprint
 Expect-Failure { Read-ApprovedSigningConfig $cfg ('0'*64) }
 Expect-Failure { Get-ApprovedSigningConfigPath $cfg }
 if($p['account'] -cne 'fixture-account'){throw 'Expected exact synthetic account.'}
 Assert-ApprovedPublicPublisher $p 'CN=Example Preview Publisher, O=Example'
 Expect-Failure { Assert-ApprovedPublicPublisher $p 'CN=Wrong, O=Wrong' }
 $metadata=New-ApprovedArtifactMetadata $p $dir
 $json=Get-Content -Raw -LiteralPath $metadata | ConvertFrom-Json
 if($json.Endpoint -cne 'https://example.codesigning.azure.net' -or $json.ExcludeCredentials.Count -ne 9 -or 'AzureCliCredential' -in $json.ExcludeCredentials){throw 'Metadata credential selection drift.'}
 Expect-Failure { New-ApprovedArtifactMetadata $p $dir }
 # Existing general PE profile may default mode=normal and express optional signing.
 foreach($normal in @($valid.Replace('required=1','required=0').Replace('mode=normal',''),$valid.Replace('required=1','').Replace('mode=normal',''))){
  [IO.File]::WriteAllText($cfg,$normal)
  $normalFingerprint=(Get-FileHash -LiteralPath $cfg -Algorithm SHA256).Hash.ToLowerInvariant()
  $normalProfile=Read-ApprovedSigningConfig $cfg $normalFingerprint
  if($normalProfile['backend'] -cne 'azure'){throw 'Normal default profile parsing refused.'}
 }
 foreach($bad in @($valid.Replace('mode=normal','mode=test'),$valid.Replace('required=1','required=2'),$valid.Replace('example.codesigning.azure.net','example.invalid'),$valid.Replace('timestamp.acs.microsoft.com','example.invalid'),($valid+"`naccount=duplicate"),($valid+"`nunknown=bad"),$valid.Replace('fixture-profile','"quoted"'))){
   [IO.File]::WriteAllText($cfg,$bad);$badFingerprint=(Get-FileHash -LiteralPath $cfg -Algorithm SHA256).Hash.ToLowerInvariant();Expect-Failure { Read-ApprovedSigningConfig $cfg $badFingerprint }
 }
 [IO.File]::Delete($cfg)
} finally {
 if(Test-Path -LiteralPath $cfg){[IO.File]::Delete($cfg)}
 Remove-PrivateSigningDirectory $dir $metadata
}
if(Test-Path -LiteralPath $dir){throw 'Temporary fixture cleanup failed.'}
'All synthetic profile, metadata, publisher and cleanup tests passed (no real configuration, Azure CLI or SignTool invoked).'

Initialize-PrivateSignerDiagnostics
$synthetic='SENSITIVE-DO-NOT-PRINT endpoint example.invalid token=0xDEADBEEF SignerSign() failed 0x8007000b timestamp token-secret'
$summary=[SpaceBrowserSignerDiagnostics]::Summarize($synthetic)
if($summary -notmatch '0X8007000B' -or $summary -notmatch 'SignerSign' -or $summary -match 'SENSITIVE|example.invalid|token-secret|DEADBEEF'){throw 'Diagnostic redaction failed.'}
$fixtureStream=[IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes(('x'*100000)+$synthetic))
try {
 $summary=[SpaceBrowserSignerDiagnostics]::Drain($fixtureStream).GetAwaiter().GetResult()
 if($summary -notmatch '0X8007000B' -or $summary -match 'SENSITIVE|token-secret|DEADBEEF'){throw 'Bounded diagnostic drain failed.'}
}finally{$fixtureStream.Dispose()}
'Bounded and redacted native diagnostic synthetic tests passed.'
