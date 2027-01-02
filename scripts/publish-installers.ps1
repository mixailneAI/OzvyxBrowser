param(
    [string]$Repository = $env:GITHUB_REPOSITORY,
    [string]$Branch = 'main'
)

$ErrorActionPreference = 'Stop'
$root = Join-Path $PWD 'installers'
$files = @(Get-ChildItem -Path $root -File | Where-Object {
    $_.Name -match '^OzvyxBrowser-Setup-[0-9]+(?:\.[0-9]+)*\.(deb|exe|pkg)$'
} | Sort-Object Name)
if ($files.Count -ne 3) {
    throw "Expected exactly three installer artifacts, found $($files.Count)"
}
$versions = @($files | ForEach-Object {
    if ($_.Name -match '^OzvyxBrowser-Setup-([0-9]+(?:\.[0-9]+)*)\.(deb|exe|pkg)$') {
        $Matches[1]
    } else {
        throw "Unexpected installer artifact: $($_.Name)"
    }
} | Sort-Object -Unique)
if ($versions.Count -ne 1) {
    throw "Installer artifacts have mixed versions: $($versions -join ', ')"
}
$version = $versions[0]
$formats = @($files | ForEach-Object {
    if ($_.Name -match '\.(deb|exe|pkg)$') { $Matches[1] }
} | Sort-Object -Unique)
if ($formats.Count -ne 3) {
    throw 'Installer artifacts must contain one DEB, EXE, and PKG'
}

$temp = Join-Path $env:TEMP "ozvyx-publish-$PID-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $temp | Out-Null
$script:PublishTemp = $temp
$script:PublishCounter = 0

function Invoke-PublishJson {
    param([string]$Method, [string]$Endpoint, [hashtable]$Body)
    $script:PublishCounter++
    $bodyPath = Join-Path $script:PublishTemp "body-$script:PublishCounter.json"
    $Body | ConvertTo-Json -Depth 8 -Compress | Set-Content -Path $bodyPath -Encoding ascii
    $output = gh api $Endpoint --method $Method --input $bodyPath 2>&1
    if ($LASTEXITCODE -ne 0) {
        throw "GitHub API $Method $Endpoint failed: $($output -join ' ')"
    }
    $output | ConvertFrom-Json
}

function Get-PublishBlob {
    param([string]$Path)
    $content = [Convert]::ToBase64String([IO.File]::ReadAllBytes($Path))
    $result = Invoke-PublishJson 'POST' "repos/$Repository/git/blobs" @{
        content = $content
        encoding = 'base64'
    }
    $result.sha
}

function Test-PublishTarget {
    param([string]$Name, [string]$BlobSha)
    $endpoint = "repos/$Repository/contents/installers/$Name"
    $existing = gh api $endpoint 2>&1
    if ($LASTEXITCODE -ne 0) {
        $text = $existing -join "`n"
        if ($text -match '404|Not Found') { return $false }
        throw "Cannot inspect ${Name}: $text"
    }
    $object = $existing | ConvertFrom-Json
    if ($object.sha -ne $BlobSha) {
        throw "Refusing to overwrite different installer artifact: $Name"
    }
    $true
}

try {
    $sources = @{}
    foreach ($file in $files) {
        $sources[$file.Name] = $file.FullName
    }
    $lines = @($files | ForEach-Object {
        $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($_.Name)"
    })
    $checksumName = "OzvyxBrowser-Setup-$version.sha256"
    $checksumPath = Join-Path $temp $checksumName
    [IO.File]::WriteAllText($checksumPath, (($lines -join "`n") + "`n"), [Text.Encoding]::ASCII)
    $sources[$checksumName] = $checksumPath

    $ref = gh api "repos/$Repository/git/ref/heads/$Branch" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the publication base ref' }
    $baseSha = $ref.object.sha
    $baseCommit = gh api "repos/$Repository/git/commits/$baseSha" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read the publication base commit' }
    $baseTree = $baseCommit.tree.sha

    $tree = @()
    foreach ($name in @($sources.Keys | Sort-Object)) {
        $path = $sources[$name]
        $blob = Get-PublishBlob $path
        $exists = Test-PublishTarget $name $blob
        if (-not $exists) {
            $tree += @{
                path = "installers/$name"
                mode = '100644'
                type = 'blob'
                sha = $blob
            }
        }
    }
    if ($tree.Count -eq 0) {
        Write-Output "OzvyxBrowser $version installers are already published"
        return
    }

    $newTree = Invoke-PublishJson 'POST' "repos/$Repository/git/trees" @{
        base_tree = $baseTree
        tree = @($tree)
    }
    $newCommit = Invoke-PublishJson 'POST' "repos/$Repository/git/commits" @{
        message = "chore: publish OzvyxBrowser $version installers [skip ci]"
        tree = $newTree.sha
        parents = @($baseSha)
    }
    Invoke-PublishJson 'PATCH' "repos/$Repository/git/refs/heads/$Branch" @{
        sha = $newCommit.sha
        force = $false
    } | Out-Null
    Write-Output "Published OzvyxBrowser $version installers in one commit"
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}
