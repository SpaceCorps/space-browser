[CmdletBinding()]param([Parameter(Mandatory)][string]$Aumid,[Parameter(Mandatory)][string]$Output)
# Run by the verified hosted CI parent in an explicitly cleared candidate environment.
# Intentionally offers only this exact packaged browser activation, not arbitrary app launching.
Set-StrictMode -Version Latest
$ErrorActionPreference='Stop'
if ($Aumid -notmatch '^SpaceCorps\.SpaceBrowser_[a-z0-9]+!Browser$' -or -not [IO.Path]::IsPathFullyQualified($Output) -or $Output.Contains('"') -or (Test-Path -LiteralPath $Output)) { throw 'Unexpected app identity or fresh output path.' }
Add-Type -Path (Join-Path $PSScriptRoot 'PackageActivation.cs')
$code=[SpaceBrowserRelease.Activation]::StartAndWait($Aumid,('--render-ppm "{0}"' -f $Output),30000)
if ($code -ne 0 -or -not (Test-Path -LiteralPath $Output -PathType Leaf)) { throw 'Registered packaged app activation/render failed.' }
