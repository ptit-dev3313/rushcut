#Requires -Version 7.4
<#
.SYNOPSIS
Publishes a new version: sets the number, commits, tags and pushes. GitHub does the rest.
.EXAMPLE
.\scripts\release.ps1          # 0.2.0 -> 0.2.1
.\scripts\release.ps1 minor    # 0.2.1 -> 0.3.0
.\scripts\release.ps1 1.0.0
#>
[CmdletBinding()]
param([string]$Version = 'patch')

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

if (git status --porcelain) { throw 'Commit your changes first.' }
if ((git branch --show-current) -ne 'main') { throw 'Releases are made from main.' }
git fetch --quiet --tags origin main
if ([int](git rev-list --count HEAD..origin/main)) { throw 'Pull the latest changes first.' }

$manifest = Get-Content Cargo.toml -Raw
if ($manifest -notmatch '(?m)^version = "(\d+)\.(\d+)\.(\d+)"') { throw 'No version in Cargo.toml.' }
$major, $minor, $patch = [int]$Matches[1], [int]$Matches[2], [int]$Matches[3]
$current = [version]"$major.$minor.$patch"
$new = switch -Regex ($Version) {
    '^patch$' { "$major.$minor.$($patch + 1)" }
    '^minor$' { "$major.$($minor + 1).0" }
    '^major$' { "$($major + 1).0.0" }
    '^\d+\.\d+\.\d+$' { $Version }
    default { throw "Use patch, minor, major or a number like 1.2.3, not '$Version'." }
}
if ([version]$new -le $current) { throw "$new is not newer than $current." }

$manifest -replace '(?m)^version = "[^"]+"', "version = `"$new`"" | Set-Content Cargo.toml -NoNewline
cargo update --workspace --quiet
git commit --quiet -m "chore: release $new" Cargo.toml Cargo.lock
git tag "v$new"
git push --atomic origin main "v$new"
Write-Host "RushCut $new is being built: $((git remote get-url origin) -replace '\.git$')/actions"
