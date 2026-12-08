# Puts a release together in the folder $Out: the setup file, the zip, and notes.md (the
# version's section of CHANGELOG.md, then .github/release-notes.md). Stops if the version
# isn't the same everywhere, or the changelog has nothing on it.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Out,
    [string]$Tag
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot

function Read-Text($path) { [IO.File]::ReadAllText((Join-Path $root $path)).Replace("`r`n", "`n") }

$version = [regex]::Match((Read-Text 'Cargo.toml'), '(?m)^version = "(.+)"').Groups[1].Value
if ($Tag -and $Tag -ne "v$version") { throw "The tag is $Tag, but Cargo.toml says $version." }
$built = (Get-Item $Exe).VersionInfo.FileVersion
if ($built -ne $version) { throw "limani.rc says $built, but Cargo.toml says $version." }

$section = '(?ms)^## \[' + [regex]::Escape($version) + '\].*?(?=^## \[|^\[[^\]]+\]: |\z)'
$changes = [regex]::Match((Read-Text 'CHANGELOG.md'), $section).Value.Trim()
if (-not $changes.Contains("`n")) { throw "CHANGELOG.md has nothing on $version." }
$notes = (Read-Text '.github/release-notes.md').Replace('{version}', $version).Trim()

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
[IO.File]::WriteAllText((Join-Path $Out 'notes.md'), "$changes`n`n$notes`n")
# The installer is Limani itself: its name is what makes it one.
Copy-Item $Exe (Join-Path $Out "limani-$version-setup.exe")
$files = @($Exe, (Join-Path $root 'README.md'), (Join-Path $root 'LICENSE'))
Compress-Archive -Force -Path $files -DestinationPath (Join-Path $Out "limani-$version.zip")
Get-ChildItem $Out | Select-Object Name, Length
