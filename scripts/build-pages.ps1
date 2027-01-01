[CmdletBinding()]
param(
    [string]$Root = (Split-Path -Parent $PSScriptRoot),
    [string]$Output = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist/pages')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = [System.IO.Path]::GetFullPath($Root)
$output = [System.IO.Path]::GetFullPath($Output)
$pages = Join-Path $root 'pages'
$installers = Join-Path $root 'installers'

if (-not (Test-Path -LiteralPath $pages -PathType Container)) {
    throw "Missing Pages source directory: $pages"
}

if (Test-Path -LiteralPath $output) {
    Remove-Item -LiteralPath $output -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $output | Out-Null

Get-ChildItem -LiteralPath $pages -File | Where-Object { $_.Name -ne 'README.md' } | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination $output -Force
}

$downloadOutput = Join-Path $output 'installers'
$files = @()
if (Test-Path -LiteralPath $installers -PathType Container) {
    New-Item -ItemType Directory -Force -Path $downloadOutput | Out-Null
    $files = @(Get-ChildItem -LiteralPath $installers -File | Where-Object { $_.Name -match '^OzvyxBrowser-Setup-.+\.(exe|deb|pkg)$' } | Sort-Object Name)
    foreach ($file in $files) {
        Copy-Item -LiteralPath $file.FullName -Destination $downloadOutput -Force
    }
}

$manifest = @($files | ForEach-Object {
    [ordered]@{
        name = $_.Name
        size = $_.Length
        url = "installers/$($_.Name)"
    }
})
$json = ConvertTo-Json -InputObject $manifest -Depth 3
[System.IO.File]::WriteAllText((Join-Path $output 'downloads.json'), $json, [System.Text.Encoding]::UTF8)

Write-Output "Pages site built in $output ($($files.Count) installers)"
