# Run in a separate pwsh process. The values are synthetic, never existing credentials.
. (Join-Path $PSScriptRoot 'WindowsReleaseCommon.ps1')
$env:GH_TOKEN='synthetic-token-never-forwarded'
$env:GITHUB_TOKEN='synthetic-token-never-forwarded'
$env:AZURE_CLIENT_SECRET='synthetic-token-never-forwarded'
$env:ACTIONS_ID_TOKEN_REQUEST_TOKEN='synthetic-token-never-forwarded'
$env:ACTIONS_RUNTIME_TOKEN='synthetic-token-never-forwarded'
$env:SPACE_BROWSER_RELEASE_TEST_SECRET='synthetic-token-never-forwarded'
$pwsh=(Get-Process -Id $PID -ErrorAction Stop).Path
$result=Invoke-CleanCandidate $pwsh @('-NoLogo','-NoProfile','-NonInteractive','-Command','[Environment]::GetEnvironmentVariables().Keys | Sort-Object')
if ($result.ExitCode -ne 0 -or $result.Overflow) { throw 'Candidate environment regression failed.' }
$keys=@($result.Output -split '\r?\n' | ForEach-Object {$_.Trim()} | Where-Object {$_})
foreach($key in @('GH_TOKEN','GITHUB_TOKEN','AZURE_CLIENT_SECRET','ACTIONS_ID_TOKEN_REQUEST_TOKEN','ACTIONS_RUNTIME_TOKEN','SPACE_BROWSER_RELEASE_TEST_SECRET')) { if ($key -in $keys) { throw 'Clean candidate inherited a synthetic credential.' } }
foreach($key in @('SystemRoot','WINDIR','TEMP','TMP')) { if ($key -notin $keys) { throw 'Required clean Windows environment variable missing.' } }
Write-Output 'Actual child process environment regression PASS: synthetic runner/signing credentials absent; Windows/temp variables present.'
