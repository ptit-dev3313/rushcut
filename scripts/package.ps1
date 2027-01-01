#Requires -Version 7.4
<#
.SYNOPSIS
Builds the Windows installer and the update package into target\dist\releases.
.DESCRIPTION
The release workflow runs this same script. Needs the .NET SDK and cargo-about.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$version = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages.
    Where({ $_.name -eq 'rushcut-app' }).version
$app = 'target\dist\app'
$releases = 'target\dist\releases'
if (Test-Path target\dist) { Remove-Item target\dist -Recurse -Force }
New-Item -ItemType Directory $app, $releases | Out-Null

cargo build --release --locked -p rushcut-app
Copy-Item target\release\rushcut-app.exe "$app\RushCut.exe"
Copy-Item LICENSE "$app\LICENSE.txt"
cargo about generate --locked --fail -c packaging\about.toml packaging\notices.hbs `
    -m crates\rushcut-app\Cargo.toml -o "$app\THIRD-PARTY-NOTICES.txt"

# The commits since the previous version are the release notes.
$previous = git tag --list 'v*' --sort=-v:refname | Where-Object { $_ -ne "v$version" } |
    Select-Object -First 1
$range = if ($previous) { "$previous..HEAD" } else { 'HEAD' }
$notes = 'target\dist\notes.md'
git log $range --no-merges --invert-grep --grep='^chore: release' --format='- %s' |
    Set-Content $notes

dotnet tool restore
dotnet vpk pack --packId RushCut --packVersion $version --runtime win-x64 --packDir $app --mainExe RushCut.exe `
    --packTitle RushCut --packAuthors RushCut --icon crates\rushcut-app\assets\icon.ico `
    --releaseNotes $notes --delta None --noPortable --outputDir $releases

Write-Host "`nRushCut $version is in $releases"
Get-ChildItem $releases | Format-Table Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } }
