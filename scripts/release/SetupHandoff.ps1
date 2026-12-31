Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if(-not ('SetupHandoff' -as [type])){Add-Type -Path (Join-Path $PSScriptRoot 'SetupHandoff.cs')}
function Get-SetupHandoffContext {
    if($env:GITHUB_REPOSITORY -cne 'SpaceCorps/space-browser' -or $env:GITHUB_RUN_ID -cnotmatch '^[1-9][0-9]*$' -or $env:GITHUB_RUN_ATTEMPT -cnotmatch '^[1-9][0-9]*$' -or $env:TAG -cnotmatch '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' -or $env:EXPECTED -cnotmatch '^[0-9a-f]{40}$' -or $env:RECIPE -cnotmatch '^[0-9a-f]{40}$' -or $env:SEAL -cnotmatch '^[0-9a-f]{40}$' -or $env:MANIFEST_SHA -cnotmatch '^[0-9a-f]{64}$'){throw 'Invalid exact handoff context.'}
    return "SpaceBrowserSetupHandoff/v1`nrepo=$env:GITHUB_REPOSITORY`nrun=$env:GITHUB_RUN_ID`nattempt=$env:GITHUB_RUN_ATTEMPT`ntag=$env:TAG`nsource=$env:EXPECTED`nrecipe=$env:RECIPE`nseal=$env:SEAL`nmanifest=$env:MANIFEST_SHA`nportable=space-browser-$env:TAG-windows-x64.zip`nsetup=space-browser-$env:TAG-windows-x64-setup.exe"
}
function Assert-SetupSealIdentity {
    $null=Get-SetupHandoffContext
    if($env:GITHUB_SHA -cne $env:SEAL -or (git rev-parse HEAD).Trim() -cne $env:SEAL -or (git rev-parse "$env:TAG^{commit}").Trim() -cne $env:EXPECTED){throw 'Exact seal and release tag identity required.'}
    $allowed=@('.github/workflows/release-seal-setup.yml','scripts/release/SetupHandoff.cs','scripts/release/SetupHandoff.ps1','scripts/release/Test-SetupHandoff.ps1')
    $changed=@(git diff --name-only $env:RECIPE $env:SEAL)
    if($LASTEXITCODE -ne 0 -or $changed.Count -eq 0 -or @($changed|Where-Object {$_ -cnotin $allowed}).Count){throw 'Seal-only correction may not change frozen packaging recipe.'}
}
function Wait-SetupHandoffArtifact([string]$Kind,[string]$Destination,[int64]$SizeLimit) {
    if($Kind -cnotin @('key','cipher') -or (Test-Path -LiteralPath $Destination)){throw 'Invalid handoff artifact output.'}
    $name="setup-handoff-$Kind-$env:GITHUB_RUN_ID-$env:GITHUB_RUN_ATTEMPT"
    $deadline=[DateTime]::UtcNow.AddMinutes(6)
    while([DateTime]::UtcNow -lt $deadline){
      $raw=gh api "repos/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID/artifacts?per_page=100"
      if($LASTEXITCODE -ne 0){throw 'Exact same-run handoff artifact lookup failed.'}
      $catalog=$raw | ConvertFrom-Json
      $match=@($catalog.artifacts | Where-Object {$_.name -ceq $name})
      if($match.Count -gt 1){throw 'Ambiguous handoff artifact.'}
      if($match.Count -eq 1){
        $a=$match[0]
        if($a.expired -or $a.workflow_run.id.ToString() -cne $env:GITHUB_RUN_ID -or $a.workflow_run.head_sha -cne $env:SEAL -or $a.id -le 0 -or $a.size_in_bytes -lt 1 -or $a.size_in_bytes -gt $SizeLimit){throw 'Exact handoff artifact identity/size refused.'}
        $id=$a.id
        gh run download $env:GITHUB_RUN_ID --repo $env:GITHUB_REPOSITORY --name $name --dir $Destination | Out-Null
        if($LASTEXITCODE -ne 0){throw 'Handoff artifact download failed.'}
        $confirm=gh api "repos/$env:GITHUB_REPOSITORY/actions/artifacts/$id"
        if($LASTEXITCODE -ne 0){throw 'Handoff artifact identity confirmation failed.'}
        $after=$confirm|ConvertFrom-Json
        if($after.id -ne $id -or $after.name -cne $name -or $after.workflow_run.id.ToString() -cne $env:GITHUB_RUN_ID -or $after.workflow_run.head_sha -cne $env:SEAL -or $after.digest -cne $a.digest){throw 'Handoff artifact changed.'}
        return $id
      }
      Start-Sleep -Seconds 10
    }
    throw 'Timed out awaiting encrypted same-run handoff.'
}
