# Package signing adapter for the already-authorized Azure Artifact Signing profile.
# Runtime reads only the known prior key=value configuration into memory; never exports or logs it.
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
function Get-ApprovedSigningConfigPath([string]$Explicit) {
    # This operator flow is restricted to the already-existing organization profile location.
    # An environment override or caller-supplied path must not redirect to another Azure profile.
    $expected=[IO.Path]::GetFullPath((Join-Path $HOME '.config\spacecorps-release\codesign.conf'))
    if(-not $Explicit -or [IO.Path]::GetFullPath($Explicit) -ine $expected){throw 'Exact previously approved profile location required.'}
    if($env:SPACECORPS_CODESIGN_CONF -and [IO.Path]::GetFullPath($env:SPACECORPS_CODESIGN_CONF) -ine $expected){throw 'Unexpected signer configuration override.'}
    if($env:AUTORELEASE_CONFIG_DIR -and [IO.Path]::GetFullPath((Join-Path $env:AUTORELEASE_CONFIG_DIR 'codesign.conf')) -ine $expected){throw 'Unexpected signer configuration directory override.'}
    return $expected
}
function Assert-TrustedMicrosoftBinary([string]$Path) {
    $signature=Get-AuthenticodeSignature -LiteralPath $Path
    if($signature.Status -ne 'Valid' -or $null -eq $signature.SignerCertificate -or $signature.SignerCertificate.GetNameInfo([Security.Cryptography.X509Certificates.X509NameType]::SimpleName,$false) -cne 'Microsoft Corporation'){throw 'Official Microsoft binary signature not valid.'}
}
function Read-ApprovedSigningConfig([string]$Path,[string]$ApprovedSha256) {
    $file=Get-Item -LiteralPath $Path -ErrorAction Stop
    if($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $file.Length -le 0 -or $file.Length -gt 65536 -or $ApprovedSha256 -cnotmatch '^[0-9a-f]{64}$'){throw 'Approved signer configuration invalid.'}
    $known=@('backend','required','mode','subject','timestamp_url','endpoint','account','profile','tenant','dlib','signtool')
    $values=[Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    try {
        $bytes=[IO.File]::ReadAllBytes($file.FullName)
        if($bytes.Length -le 0 -or $bytes.Length -gt 65536 -or [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant() -cne $ApprovedSha256){throw 'Approved signer configuration fingerprint mismatch.'}
        $decoded=[Text.UTF8Encoding]::new($false,$true).GetString($bytes).TrimStart([char]0xfeff)
        foreach($raw in ($decoded -split '\r?\n')){
            $line=$raw.TrimStart();if(-not $line -or $line.StartsWith('#')){continue}
            $at=$line.IndexOf('=');if($at -lt 1){throw 'Invalid signer config line.'}
            $key=$line.Substring(0,$at).TrimEnd();$value=$line.Substring($at+1).Trim()
            if($key -cnotin $known -or $values.ContainsKey($key) -or -not $value -or $value -match '[\x00-\x1f\x7f]' -or $value.StartsWith('"') -or $value.StartsWith("'")){throw 'Invalid or duplicate approved signer key.'}
            $values.Add($key,$value)
        }
        foreach($key in @('backend','subject','endpoint','account','profile','dlib')){if(-not $values.ContainsKey($key)){throw 'Required approved signer field missing.'}}
        # The inspected existing PE helper defaults C_REQUIRED=0 and C_MODE=normal.
        # Its optional unsigned fallback is NOT inherited here: this release adapter always
        # requires successful native signing plus timestamp, publisher and package verification.
        # An absent mode is the documented normal default; explicit test is always refused.
        if($values['backend'] -cne 'azure' -or ($values.ContainsKey('required') -and $values['required'] -cnotin @('0','1')) -or ($values.ContainsKey('mode') -and $values['mode'] -cne 'normal')){throw 'Only normal Azure Artifact Signing is authorized.'}
        $endpoint=[Uri]$values['endpoint']
        if(-not $endpoint.IsAbsoluteUri -or $endpoint.Scheme -cne 'https' -or $endpoint.Host -notmatch '^[a-z0-9.-]+\.codesigning\.azure\.net$' -or $endpoint.UserInfo -or $endpoint.Query -or $endpoint.Fragment -or $endpoint.AbsolutePath -ne '/' -or -not $endpoint.IsDefaultPort){throw 'Approved Azure signing endpoint invalid.'}
        foreach($key in @('account','profile')){if($values[$key] -cnotmatch '^[A-Za-z0-9._-]{1,128}$'){throw 'Approved profile identifier invalid.'}}
        if($values.ContainsKey('tenant') -and $values['tenant'] -cnotmatch '^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$'){throw 'Approved tenant format invalid.'}
        if($values.ContainsKey('timestamp_url')){
            $stamp=[Uri]$values['timestamp_url'];if(-not $stamp.IsAbsoluteUri -or $stamp.Scheme -notin @('http','https') -or $stamp.Host -cne 'timestamp.acs.microsoft.com' -or $stamp.UserInfo -or $stamp.Query -or $stamp.Fragment -or $stamp.AbsolutePath -ne '/' -or -not $stamp.IsDefaultPort){throw 'Non-Microsoft timestamp URL not authorized.'}
        }
        # The actual signing operation always uses the official HTTPS timestamp service.
        return $values
    }catch{throw 'Approved signer configuration refused (values not disclosed).'}
}
function New-ApprovedArtifactMetadata($Profile,[string]$Directory) {
    if(-not (Test-Path -LiteralPath $Directory -PathType Container)){throw 'Fresh metadata directory required.'}
    $path=Join-Path $Directory 'artifact-signing-metadata.json'
    if(Test-Path -LiteralPath $path){throw 'Metadata path already exists.'}
    $metadata=[ordered]@{
        Endpoint=$Profile['endpoint'].TrimEnd('/')
        CodeSigningAccountName=$Profile['account']
        CertificateProfileName=$Profile['profile']
        ExcludeCredentials=@('EnvironmentCredential','ManagedIdentityCredential','WorkloadIdentityCredential','SharedTokenCacheCredential','VisualStudioCredential','VisualStudioCodeCredential','AzurePowerShellCredential','AzureDeveloperCliCredential','InteractiveBrowserCredential')
    }
    [IO.File]::WriteAllText($path,($metadata | ConvertTo-Json -Depth 4 -Compress),[Text.UTF8Encoding]::new($false))
    return $path
}
function Assert-ApprovedPublicPublisher($Profile,[string]$Publisher) {
    # The required existing config subject must correspond to the caller's previously verified public DN.
    # The actual signed PE and package certificate are then independently checked against the exact DN.
    if($Publisher -cnotmatch '^CN=([^,]+),'){throw 'Expected verified public certificate subject required.'}
    $cn=$Matches[1];$subject=$Profile['subject']
    if($subject -cne $cn -and $subject -cne "CN=$cn" -and $subject -cne $Publisher){throw 'Approved signer subject does not match expected public publisher.'}
}
function Get-ApprovedSigningDlib($Profile) {
    $dlib=(Get-Item -LiteralPath $Profile['dlib'] -ErrorAction Stop).FullName
    if([IO.Path]::GetFileName($dlib) -cne 'Azure.CodeSigning.Dlib.dll' -or -not (Test-Path -LiteralPath $dlib -PathType Leaf)){throw 'Configured official signing DLIB unavailable.'}
    Assert-TrustedMicrosoftBinary $dlib
    $runtime=Join-Path ([IO.Path]::GetDirectoryName($dlib)) (([IO.Path]::GetFileNameWithoutExtension($dlib))+'.runtimeconfig.json')
    $required=8
    if(Test-Path -LiteralPath $runtime -PathType Leaf){try{$r=Get-Content -Raw -LiteralPath $runtime | ConvertFrom-Json;$required=([version]$r.runtimeOptions.framework.version).Major}catch{throw 'Signing client runtime configuration invalid.'}}
    $dotnet=Get-Command dotnet -ErrorAction Stop
    $runtimes=@(& $dotnet.Source --list-runtimes 2>$null)
    if($LASTEXITCODE -ne 0 -or -not ($runtimes | Where-Object {$_ -match '^Microsoft\.NETCore\.App\s+(\d+)\.' -and [int]$Matches[1] -ge $required})){throw 'Existing required signing client .NET runtime unavailable.'}
    return $dlib
}
function Assert-ExistingAzureCliSession($Profile) {
    # Check only the existing CLI context; never invoke login, fetch/print an access token or grant permissions.
    $az=Get-Command az -ErrorAction Stop
    if($Profile.ContainsKey('tenant')){
        $tenant=@(& $az.Source account show --query tenantId --output tsv --only-show-errors 2>$null)
        if($LASTEXITCODE -ne 0 -or ($tenant -join '').Trim() -ine $Profile['tenant']){throw 'Existing approved Azure CLI tenant/session unavailable.'}
    }else{
        & $az.Source account show --output none --only-show-errors 2>&1 | Out-Null
        if($LASTEXITCODE -ne 0){throw 'Existing approved Azure CLI session unavailable.'}
    }
}
function New-PrivateSigningDirectory {
    $path=Join-Path ([IO.Path]::GetTempPath()) ('space-browser-msix-signing-'+[guid]::NewGuid().ToString('N'))
    if(Test-Path -LiteralPath $path){throw 'Fresh metadata directory required.'}
    $dir=New-Item -ItemType Directory -Path $path
    try {
        $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User
        $acl=[Security.AccessControl.DirectorySecurity]::new()
        $acl.SetAccessRuleProtection($true,$false)
        $rule=[Security.AccessControl.FileSystemAccessRule]::new($sid,[Security.AccessControl.FileSystemRights]::FullControl,([Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [Security.AccessControl.InheritanceFlags]::ObjectInherit),[Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow)
        $acl.AddAccessRule($rule); Set-Acl -LiteralPath $dir.FullName -AclObject $acl
        return $dir.FullName
    }catch{[IO.Directory]::Delete($dir.FullName,$false);throw 'Private ephemeral signing directory could not be restricted.'}
}
function Remove-PrivateSigningDirectory([string]$Directory,[string]$Metadata) {
    # Only the exact newly created metadata file and empty directory; never recursive cleanup.
    if($Metadata){
        $expected=Join-Path $Directory 'artifact-signing-metadata.json'
        if($Metadata -cne $expected){throw 'Unexpected metadata cleanup target.'}
        [IO.File]::Delete($Metadata)
    }else{
        $expected=Join-Path $Directory 'artifact-signing-metadata.json'
        if(Test-Path -LiteralPath $expected -PathType Leaf){[IO.File]::Delete($expected)}
    }
    [IO.Directory]::Delete($Directory,$false)
}
function Invoke-ApprovedPackageSigner([string]$Executable,[string[]]$Arguments) {
    $limit=240
    if($env:SPACECORPS_CODESIGN_LIMIT){if($env:SPACECORPS_CODESIGN_LIMIT -notmatch '^[1-9][0-9]{0,2}$' -or [int]$env:SPACECORPS_CODESIGN_LIMIT -gt 600){throw 'Approved signer timeout invalid.'};$limit=[int]$env:SPACECORPS_CODESIGN_LIMIT}
    # This is the trusted installed SDK, not a candidate executable. It uses the already-approved CLI
    # context; do not export tokens, copy credentials, use shell interpolation, or log native output.
    $info=[Diagnostics.ProcessStartInfo]::new();$info.FileName=$Executable;$info.UseShellExecute=$false;$info.CreateNoWindow=$true;$info.RedirectStandardOutput=$true;$info.RedirectStandardError=$true
    foreach($arg in $Arguments){$info.ArgumentList.Add($arg)}
    $process=[Diagnostics.Process]::Start($info)
    try {
        $stdout=$process.StandardOutput.BaseStream.CopyToAsync([IO.Stream]::Null);$stderr=$process.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        if(-not $process.WaitForExit($limit*1000)){try{$process.Kill($true)}catch{};[void]$process.WaitForExit(5000);throw 'Authorized package signing timed out; do not distribute.'}
        if(-not [Threading.Tasks.Task]::WaitAll([Threading.Tasks.Task[]]@($stdout,$stderr),5000) -or $process.ExitCode -ne 0){throw 'Authorized package signing failed; do not distribute.'}
    }finally{$process.Dispose()}
}
