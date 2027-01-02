[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Root,

    [Parameter(Mandatory = $true)]
    [string]$Binary,

    [Parameter(Mandatory = $true)]
    [string]$Output,

    [string]$LoaderSha256 = '',

    [switch]$GnuRuntime
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Resolve-FromRoot {
    param(
        [string]$RootPath,
        [string]$Path
    )

    if ([System.IO.Path]::IsPathRooted($Path)) {
        return [System.IO.Path]::GetFullPath($Path)
    }
    return [System.IO.Path]::GetFullPath((Join-Path $RootPath $Path))
}

$root = [System.IO.Path]::GetFullPath($Root)
if (-not (Test-Path -LiteralPath $root -PathType Container)) {
    throw "Missing repository root: $root"
}
$binary = Resolve-FromRoot $root $Binary
$output = Resolve-FromRoot $root $Output
if (-not (Test-Path -LiteralPath $binary -PathType Leaf)) {
    throw "Missing Windows binary: $binary"
}

New-Item -ItemType Directory -Force -Path $output | Out-Null
$outputBinary = Join-Path $output 'OzvyxBrowser.exe'
if ($binary -ne $outputBinary) {
    Copy-Item -LiteralPath $binary -Destination $outputBinary -Force
}

$requiredPages = @(
    'chrome.html',
    'start.html',
    'search.html',
    'settings.html',
    'article.html',
    'bookmarks.html',
    'downloads.html'
)
foreach ($page in $requiredPages) {
    if (-not (Test-Path -LiteralPath (Join-Path $root $page) -PathType Leaf)) {
        throw "Missing HTML page: $page"
    }
}
Get-ChildItem -Path (Join-Path $root '*.html') -File | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination $output -Force
}

$assetsSource = Join-Path $root 'assets'
$assetsOutput = Join-Path $output 'assets'
if (-not (Test-Path -LiteralPath $assetsSource -PathType Container)) {
    throw "Missing assets directory: $assetsSource"
}
if (Test-Path -LiteralPath $assetsOutput) {
    Remove-Item -LiteralPath $assetsOutput -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $assetsOutput | Out-Null
Copy-Item -Path (Join-Path $assetsSource '*') -Destination $assetsOutput -Recurse -Force

# The RGBA icon is embedded at compile time; copy it when present and fail
# clearly if the source references it but the asset was not checked out.
$rgbaSource = Join-Path $assetsSource 'ozvyx-browser.rgba'
$mainSource = Join-Path $root 'src\main.rs'
if (Test-Path -LiteralPath $mainSource -PathType Leaf) {
    $mainText = Get-Content -LiteralPath $mainSource -Raw
    if ($mainText -match 'ozvyx-browser\.rgba' -and
        -not (Test-Path -LiteralPath $rgbaSource -PathType Leaf)) {
        throw 'assets/ozvyx-browser.rgba is required by src/main.rs'
    }
}
if (Test-Path -LiteralPath $rgbaSource -PathType Leaf) {
    $rgbaOutput = Join-Path $assetsOutput 'ozvyx-browser.rgba'
    if (-not (Test-Path -LiteralPath $rgbaOutput -PathType Leaf)) {
        throw "Failed to stage assets/ozvyx-browser.rgba"
    }
}

$license = Join-Path $root 'LICENSE'
if (-not (Test-Path -LiteralPath $license -PathType Leaf)) {
    throw "Missing LICENSE: $license"
}
Copy-Item -LiteralPath $license -Destination $output -Force

# Select the loader from the exact locked crate version. Do not choose an
# arbitrary DLL when more than one webview2-com-sys version is cached.
$lockPath = Join-Path $root 'Cargo.lock'
if (-not (Test-Path -LiteralPath $lockPath -PathType Leaf)) {
    throw "Missing Cargo.lock: $lockPath"
}
$lock = Get-Content -LiteralPath $lockPath -Raw
$packagePattern = '(?ms)^\[\[package\]\]\r?\nname = "webview2-com-sys"\r?\nversion = "([^"]+)"'
if ($lock -notmatch $packagePattern) {
    throw 'Cannot find webview2-com-sys in Cargo.lock'
}
$webView2Version = $Matches[1]
$cargoHome = $env:CARGO_HOME
if ([string]::IsNullOrWhiteSpace($cargoHome)) {
    $userProfile = $env:USERPROFILE
    if ([string]::IsNullOrWhiteSpace($userProfile)) {
        $userProfile = [Environment]::GetFolderPath('UserProfile')
    }
    if ([string]::IsNullOrWhiteSpace($userProfile)) {
        throw 'Cannot determine the user profile for the Cargo registry'
    }
    $cargoHome = Join-Path $userProfile '.cargo'
}
$loaderPattern = Join-Path $cargoHome "registry/src/*/webview2-com-sys-$webView2Version/x64/WebView2Loader.dll"
$loaders = @(Get-ChildItem -Path $loaderPattern -File -ErrorAction SilentlyContinue | Sort-Object FullName)
if ($loaders.Count -eq 0) {
    throw "No WebView2 loader found for webview2-com-sys $webView2Version"
}
$loaderHashes = @($loaders | ForEach-Object { (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash })
$uniqueLoaderHashes = @($loaderHashes | Select-Object -Unique)
if ($uniqueLoaderHashes.Count -ne 1) {
    throw "Conflicting WebView2Loader.dll copies for webview2-com-sys $webView2Version"
}
$loader = $loaders[0]
if ($LoaderSha256) {
    $actualLoaderHash = (Get-FileHash -Path $loader.FullName -Algorithm SHA256).Hash
    if ($actualLoaderHash -ne $LoaderSha256) {
        throw "WebView2Loader.dll SHA256 mismatch: expected $LoaderSha256, got $actualLoaderHash"
    }
}
Copy-Item -LiteralPath $loader.FullName -Destination (Join-Path $output 'WebView2Loader.dll') -Force

if ($GnuRuntime) {
    $searchDirs = @()
    if (-not [string]::IsNullOrWhiteSpace($env:MINGW_BIN)) {
        $searchDirs += ($env:MINGW_BIN -split '[;]')
    }
    foreach ($toolName in @('windres', 'gcc', 'g++')) {
        $tool = Get-Command $toolName -ErrorAction SilentlyContinue
        if ($tool -and $tool.CommandType -eq 'Application' -and
            -not [string]::IsNullOrWhiteSpace($tool.Source)) {
            $searchDirs += (Split-Path -Parent $tool.Source)
        }
    }
    $searchDirs = @($searchDirs | Sort-Object -Unique)

    foreach ($dllName in @('libgcc_s_seh-1.dll', 'libstdc++-6.dll', 'libwinpthread-1.dll')) {
        $dllPath = $null
        foreach ($dir in $searchDirs) {
            if ([string]::IsNullOrWhiteSpace($dir)) {
                continue
            }
            $candidate = Join-Path $dir $dllName
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $dllPath = $candidate
                break
            }
        }
        if (-not $dllPath) {
            $dllCommand = Get-Command $dllName -ErrorAction SilentlyContinue
            if ($dllCommand -and $dllCommand.CommandType -eq 'Application') {
                $dllPath = $dllCommand.Source
            }
        }
        if (-not $dllPath -or -not (Test-Path -LiteralPath $dllPath -PathType Leaf)) {
            throw "Missing $dllName; add the MinGW bin directory to PATH or set MINGW_BIN"
        }
        Copy-Item -LiteralPath $dllPath -Destination (Join-Path $output $dllName) -Force
    }
}

Write-Output "Staged Windows files in $output"
