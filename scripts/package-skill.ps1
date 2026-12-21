#Requires -Version 5.1
[CmdletBinding()]
param(
    [string]$OutputDir = "",
    [ValidateSet("debug", "release")]
    [string]$Configuration = "release",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
if (-not $OutputDir) { $OutputDir = Join-Path $Root "skills\iprogress" }

if (-not $SkipBuild) {
    if ($Configuration -eq "release") {
        Write-Host "Building release binaries..." -ForegroundColor Cyan
        cargo build --release --workspace
    } else {
        Write-Host "Building debug binaries..." -ForegroundColor Cyan
        cargo build --workspace
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
}

$sourceBin = Join-Path $Root "target\$Configuration"
$binaries = @("iprogressd.exe", "iprogress.exe", "iprogress-viewer.exe")
foreach ($binary in $binaries) {
    $path = Join-Path $sourceBin $binary
    if (-not (Test-Path $path)) {
        throw "missing $path; build the workspace first or omit -SkipBuild"
    }
}

$sourceSkill = Join-Path $Root "skills\iprogress"
$sourceTs = Join-Path $Root "sdk\typescript"
$sourcePy = Join-Path $Root "sdk\python"
if (Get-Command npm -ErrorAction SilentlyContinue) {
    Write-Host "Building TypeScript SDK..." -ForegroundColor Cyan
    Push-Location $sourceTs
    try {
        if (-not (Test-Path "node_modules")) {
            npm install --no-audit --no-fund
            if ($LASTEXITCODE -ne 0) { throw "TypeScript SDK dependency install failed" }
        }
        npm run build
        if ($LASTEXITCODE -ne 0) { throw "TypeScript SDK build failed" }
    } finally {
        Pop-Location
    }
} elseif (-not (Test-Path (Join-Path $sourceTs "dist\index.js"))) {
    throw "missing sdk\typescript\dist\index.js and npm is not available"
}

New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path $OutputDir).Path
$binDir = Join-Path $OutputDir "bin\win-x64"
$sdkDir = Join-Path $OutputDir "sdk"
$tsTarget = Join-Path $sdkDir "typescript"
$pyTarget = Join-Path $sdkDir "python"

foreach ($path in @($binDir, $sdkDir)) {
    if (Test-Path $path) { Remove-Item -Recurse -Force $path }
}
New-Item -ItemType Directory -Force -Path $binDir, $tsTarget, $pyTarget | Out-Null

foreach ($binary in $binaries) {
    Copy-Item -Force (Join-Path $sourceBin $binary) (Join-Path $binDir $binary)
}
foreach ($item in @("package.json", "package-lock.json", "tsconfig.json", "src", "dist", "test", "examples", "README.md", "LICENSE")) {
    $path = Join-Path $sourceTs $item
    if (Test-Path $path) { Copy-Item -Recurse -Force $path (Join-Path $tsTarget $item) }
}
foreach ($item in @("pyproject.toml", "iprogress", "examples", "tests", "README.md", "LICENSE")) {
    $path = Join-Path $sourcePy $item
    if (Test-Path $path) { Copy-Item -Recurse -Force $path (Join-Path $pyTarget $item) }
}
Get-ChildItem -Path $pyTarget -Recurse -Directory -Filter "__pycache__" -ErrorAction SilentlyContinue |
    Remove-Item -Recurse -Force
Get-ChildItem -Path $pyTarget -Recurse -File -Include "*.pyc", "*.pyo" -ErrorAction SilentlyContinue |
    Remove-Item -Force

$contractsTarget = Join-Path $OutputDir "contracts"
if (Test-Path $contractsTarget) { Remove-Item -Recurse -Force $contractsTarget }
Copy-Item -Recurse -Force (Join-Path $Root "contracts") $contractsTarget

$brandTarget = Join-Path $OutputDir "brand\masters"
if (Test-Path $brandTarget) { Remove-Item -Recurse -Force $brandTarget }
New-Item -ItemType Directory -Force -Path $brandTarget | Out-Null
foreach ($item in @("iprogress-horizontal.svg", "iprogress-horizontal-dark.svg")) {
    Copy-Item -Force (Join-Path $Root "brand\masters\$item") (Join-Path $brandTarget $item)
}

$resolvedSourceSkill = (Resolve-Path $sourceSkill).Path
if ($resolvedSourceSkill -ne $OutputDir) {
    foreach ($item in @("SKILL.md", "README.md")) {
        $path = Join-Path $sourceSkill $item
        if (Test-Path $path) { Copy-Item -Force $path (Join-Path $OutputDir $item) }
    }
}

$version = (Select-String -Path (Join-Path $Root "Cargo.toml") -Pattern '^version = "([^"]+)"' |
    Select-Object -First 1).Matches.Groups[1].Value
$hashes = [ordered]@{}
foreach ($binary in $binaries) {
    $hashes[$binary] = (Get-FileHash (Join-Path $binDir $binary) -Algorithm SHA256).Hash.ToLowerInvariant()
}
$manifest = [ordered]@{
    name = "iprogress"
    version = $version
    platform = "windows-x64"
    entry = "SKILL.md"
    bin = "bin/win-x64"
    sdk = [ordered]@{
        typescript = "sdk/typescript"
        python = "sdk/python"
    }
    sha256 = $hashes
} | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText(
    (Join-Path $OutputDir "manifest.json"),
    $manifest,
    (New-Object System.Text.UTF8Encoding($false))
)

Write-Host ""
Write-Host "Skill artifact: $OutputDir" -ForegroundColor Green
Write-Host "  SKILL.md"
Write-Host "  README.md"
Write-Host "  manifest.json"
Write-Host "  bin\win-x64\  ($($binaries -join ', '))"
Write-Host "  sdk\typescript\"
Write-Host "  sdk\python\"
Write-Host "  contracts\v1\"
Write-Host "  brand\masters\  (logo lockups for READMEs)"
Write-Host ""
Write-Host "Copy this directory to an agent skills root, for example:"
Write-Host "  %USERPROFILE%\.config\opencode\skills\iprogress"
