$ErrorActionPreference='Stop'
. "$PSScriptRoot/SetupHandoff.ps1"
$d=Join-Path ([IO.Path]::GetTempPath()) ('space-browser-handoff-test-'+[guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $d)
function PathOf([string]$n){Join-Path $d $n}
function Expect-Failure([scriptblock]$body){$ok=$false;try{& $body}catch{$ok=$true};if(-not $ok){throw 'Expected encrypted handoff rejection.'}}
try {
 [SetupHandoff]::Generate((PathOf 'private'),(PathOf 'public'))
 [SetupHandoff]::Generate((PathOf 'other-private'),(PathOf 'other-public'))
 [IO.File]::WriteAllText((PathOf 'zip'),'synthetic portable')
 [IO.File]::WriteAllText((PathOf 'setup'),'synthetic installer')
 $ctx='repo/run/attempt/source/recipe/manifest'
 [SetupHandoff]::Encrypt((PathOf 'public'),(PathOf 'zip'),(PathOf 'setup'),(PathOf 'cipher'),$ctx)
 [SetupHandoff]::Decrypt((PathOf 'private'),(PathOf 'public'),(PathOf 'cipher'),(PathOf 'out-zip'),(PathOf 'out-setup'),$ctx)
 if((Get-Content -Raw (PathOf 'out-zip')) -cne 'synthetic portable' -or (Get-Content -Raw (PathOf 'out-setup')) -cne 'synthetic installer'){throw 'Roundtrip mismatch.'}
 Expect-Failure {[SetupHandoff]::Decrypt((PathOf 'other-private'),(PathOf 'other-public'),(PathOf 'cipher'),(PathOf 'wrong-zip'),(PathOf 'wrong-setup'),$ctx)}
 Expect-Failure {[SetupHandoff]::Decrypt((PathOf 'private'),(PathOf 'public'),(PathOf 'cipher'),(PathOf 'replay-zip'),(PathOf 'replay-setup'),$ctx+'-other-attempt')}
 $bad=[IO.File]::ReadAllBytes((PathOf 'cipher'));$bad[$bad.Length-1]=$bad[$bad.Length-1] -bxor 1;[IO.File]::WriteAllBytes((PathOf 'tampered'),$bad)
 Expect-Failure {[SetupHandoff]::Decrypt((PathOf 'private'),(PathOf 'public'),(PathOf 'tampered'),(PathOf 'bad-zip'),(PathOf 'bad-setup'),$ctx)}
 'Encrypted handoff synthetic roundtrip, wrong-key, replay and tamper tests passed.'
}finally{
 foreach($p in Get-ChildItem -LiteralPath $d -File){[IO.File]::Delete($p.FullName)}
 [IO.Directory]::Delete($d,$false)
}
