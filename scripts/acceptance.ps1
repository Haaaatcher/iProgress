#Requires -Version 5.1
[CmdletBinding()]
param(
    [switch]$IncludeViewer,
    [ValidateRange(1, 300)]
    [int]$ViewerObserveSeconds = 15
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

function Write-Step([string]$Name) {
    Write-Host ""
    Write-Host "== $Name ==" -ForegroundColor Cyan
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Get-FreePort {
    $listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = ([System.Net.IPEndPoint]$listener.LocalEndpoint).Port
    $listener.Stop()
    return $port
}

function Wait-Health([string]$Url, [string]$DataDir, [int]$Attempts = 100) {
    $tokenFile = Join-Path $DataDir "token"
    for ($i = 0; $i -lt $Attempts; $i++) {
        Start-Sleep -Milliseconds 100
        if (-not (Test-Path $tokenFile)) { continue }
        $token = (Get-Content $tokenFile -Raw).Trim()
        if (-not $token) { continue }
        try {
            $health = Invoke-RestMethod -Uri "$Url/v1/health" -Headers @{ Authorization = "Bearer $token" } -TimeoutSec 2
            if ($health.status -eq "ok") { return $token }
        } catch {
            # service is still starting
        }
    }
    throw "iprogressd did not become healthy at $Url"
}

function Start-TestDaemon([string]$DataDir, [int]$Port, [bool]$Viewer) {
    New-Item -ItemType Directory -Force -Path $DataDir | Out-Null
    $env:IPROGRESS_DATA_DIR = $DataDir
    $env:IPROGRESS_PORT = "$Port"
    $env:IPROGRESS_URL = "http://127.0.0.1:$Port"
    Remove-Item Env:\IPROGRESS_TOKEN -ErrorAction SilentlyContinue
    Remove-Item Env:\IPROGRESS_VIEWER_BIN -ErrorAction SilentlyContinue
    Remove-Item Env:\IPROGRESS_DAEMON_BIN -ErrorAction SilentlyContinue
    if ($Viewer) {
        Remove-Item Env:\IPROGRESS_DISABLE_VIEWER -ErrorAction SilentlyContinue
    } else {
        $env:IPROGRESS_DISABLE_VIEWER = "1"
    }
    $binary = Join-Path $Root "target\debug\iprogressd.exe"
    return Start-Process -FilePath $binary -PassThru -WindowStyle Hidden
}

function Post-Event([string]$Url, [string]$Token, [hashtable]$Event) {
    return Invoke-RestMethod -Uri "$Url/v1/events" -Method Post `
        -Headers @{ Authorization = "Bearer $Token"; "Content-Type" = "application/json" } `
        -Body ($Event | ConvertTo-Json -Depth 8)
}

function Post-Lease([string]$Url, [string]$Token, [hashtable]$Lease) {
    return Invoke-RestMethod -Uri "$Url/v1/ui-clients/lease" -Method Post `
        -Headers @{ Authorization = "Bearer $Token"; "Content-Type" = "application/json" } `
        -Body ($Lease | ConvertTo-Json -Depth 8)
}

function Stop-TestService([string]$DataDir) {
    $serviceFile = Join-Path $DataDir "service.json"
    if (Test-Path $serviceFile) {
        try {
            $info = Get-Content $serviceFile -Raw | ConvertFrom-Json
            if ($info.pid) { Stop-Process -Id $info.pid -Force -ErrorAction SilentlyContinue }
        } catch {
            # service metadata may already be gone
        }
    }
    Start-Sleep -Milliseconds 300
}

function Wait-Viewer([bool]$Present, [int]$TimeoutMs = 8000) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    while ([DateTime]::UtcNow -lt $deadline) {
        $process = Get-Process iprogress-viewer -ErrorAction SilentlyContinue
        if ($Present -and $process) { return $process | Select-Object -First 1 }
        if (-not $Present -and -not $process) { return $null }
        Start-Sleep -Milliseconds 150
    }
    throw "viewer did not become $(if ($Present) { 'available' } else { 'unavailable' }) in $TimeoutMs ms"
}

try {
    Write-Step "Toolchain"
    foreach ($command in @("cargo", "node", "npm", "python")) {
        $resolved = Get-Command $command -ErrorAction SilentlyContinue
        Assert-True ($null -ne $resolved) "missing required command: $command"
    }
    cargo --version
    node --version
    npm --version
    python --version

    Write-Step "Rust build and tests"
    cargo build --workspace
    Assert-True ($LASTEXITCODE -eq 0) "cargo build failed"
    cargo test --workspace
    Assert-True ($LASTEXITCODE -eq 0) "cargo test failed"

    Write-Step "TypeScript SDK build and tests"
    Push-Location (Join-Path $Root "sdk\typescript")
    try {
        if (-not (Test-Path "node_modules")) {
            npm install --no-audit --no-fund
            Assert-True ($LASTEXITCODE -eq 0) "npm install failed"
        }
        npm test
        Assert-True ($LASTEXITCODE -eq 0) "TypeScript SDK tests failed"
    } finally {
        Pop-Location
    }

    Write-Step "OpenCode plugin build and tests"
    Push-Location (Join-Path $Root "plugins\opencode")
    try {
        if (-not (Test-Path "node_modules")) {
            npm install --no-audit --no-fund
            Assert-True ($LASTEXITCODE -eq 0) "OpenCode plugin npm install failed"
        }
        npm test
        Assert-True ($LASTEXITCODE -eq 0) "OpenCode plugin tests failed"
    } finally {
        Pop-Location
    }

    Write-Step "Python SDK tests"
    Push-Location (Join-Path $Root "sdk\python")
    try {
        $env:PYTHONPATH = (Get-Location).Path
        python -m unittest discover -s tests -v
        Assert-True ($LASTEXITCODE -eq 0) "Python SDK tests failed"
    } finally {
        Pop-Location
    }

    Write-Step "HTTP end-to-end"
    $httpPort = Get-FreePort
    $httpData = Join-Path $Root "target\acceptance\http"
    Remove-Item -Recurse -Force $httpData -ErrorAction SilentlyContinue
    $daemon = Start-TestDaemon $httpData $httpPort $false
    try {
        $token = Wait-Health "http://127.0.0.1:$httpPort" $httpData
        $env:IPROGRESS_DEMO_STEPS = "8"
        $env:IPROGRESS_DEMO_DELAY_MS = "60"

        node (Join-Path $Root "sdk\typescript\examples\demo.mjs")
        Assert-True ($LASTEXITCODE -eq 0) "TypeScript demo failed"
        python (Join-Path $Root "sdk\python\examples\demo.py")
        Assert-True ($LASTEXITCODE -eq 0) "Python demo failed"

        Start-Sleep -Milliseconds 300
        $url = "http://127.0.0.1:$httpPort"
        $runs = Invoke-RestMethod -Uri "$url/v1/runs" -Headers @{ Authorization = "Bearer $token" }
        Assert-True ($runs.runs.Count -eq 2) "expected 2 runs, got $($runs.runs.Count)"
        foreach ($run in $runs.runs) {
            Assert-True ($run.status -eq "completed") "run $($run.run_id) ended as $($run.status)"
            Assert-True ($run.progress.current -eq 8) "run $($run.run_id) progress was $($run.progress.current)"
        }

        $first = $runs.runs | Select-Object -First 1
        $events = Invoke-RestMethod -Uri "$url/v1/runs/$($first.run_id)/events" `
            -Headers @{ Authorization = "Bearer $token" }
        Assert-True ($events.events.Count -eq 11) "expected 11 events, got $($events.events.Count)"
        Assert-True ($events.events[0].type -eq "run.started") "first event was not run.started"
        Assert-True ($events.events[-1].type -eq "run.completed") "last event was not run.completed"

        $unauthorized = $false
        try {
            Invoke-RestMethod -Uri "$url/v1/runs" -TimeoutSec 2 | Out-Null
        } catch {
            $unauthorized = $_.Exception.Response.StatusCode.value__ -eq 401
        }
        Assert-True $unauthorized "unauthenticated request was not rejected with 401"

        node (Join-Path $Root "scripts\sse-smoke.mjs")
        Assert-True ($LASTEXITCODE -eq 0) "SSE smoke test failed"
        node (Join-Path $Root "scripts\plugin-smoke.mjs")
        Assert-True ($LASTEXITCODE -eq 0) "OpenCode plugin smoke test failed"
        Write-Host "HTTP, SDK, auth, SSE and OpenCode plugin checks passed ($httpPort)"
    } finally {
        Stop-Process -Id $daemon.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    }

    Write-Step "Skill artifact and CLI"
    $artifact = Join-Path $Root "target\acceptance\skill\iprogress"
    Remove-Item -Recurse -Force (Split-Path $artifact -Parent) -ErrorAction SilentlyContinue
    & (Join-Path $Root "scripts\package-skill.ps1") -SkipBuild -Configuration debug -OutputDir $artifact
    Assert-True ($LASTEXITCODE -eq 0) "package-skill.ps1 failed"
    foreach ($name in @("iprogressd.exe", "iprogress.exe", "iprogress-viewer.exe")) {
        Assert-True (Test-Path (Join-Path $artifact "bin\win-x64\$name")) "artifact missing $name"
    }
    Assert-True (Test-Path (Join-Path $artifact "manifest.json")) "artifact missing manifest"
    Assert-True (Test-Path (Join-Path $artifact "sdk\typescript\dist\index.js")) "artifact missing TypeScript SDK"
    Assert-True (Test-Path (Join-Path $artifact "sdk\python\iprogress\__init__.py")) "artifact missing Python SDK"
    Assert-True (Test-Path (Join-Path $artifact "contracts\v1\event.schema.json")) "artifact missing contract schema"
    $skillFile = Join-Path $artifact "SKILL.md"
    Assert-True (Test-Path $skillFile) "artifact missing SKILL.md"
    $skillText = Get-Content $skillFile -Raw
    foreach ($needle in @("name: iprogress", "withRun", "with_run", "bin\win-x64", "sdk\typescript", "sdk\python", "ensure", "batch")) {
        Assert-True ($skillText.Contains($needle)) "skill missing required guidance: $needle"
    }
    Write-Host "complete Skill artifact and authoring guidance verified"

    $cliPort = Get-FreePort
    $cliData = Join-Path $Root "target\acceptance\cli"
    Remove-Item -Recurse -Force $cliData -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $cliData | Out-Null
    $env:IPROGRESS_DATA_DIR = $cliData
    $env:IPROGRESS_PORT = "$cliPort"
    $env:IPROGRESS_URL = "http://127.0.0.1:$cliPort"
    $env:IPROGRESS_DISABLE_VIEWER = "1"
    Remove-Item Env:\IPROGRESS_TOKEN -ErrorAction SilentlyContinue
    $cli = Join-Path $artifact "bin\win-x64\iprogress.exe"
    try {
        & $cli ensure
        Assert-True ($LASTEXITCODE -eq 0) "iprogress ensure failed"
        $token = Wait-Health "http://127.0.0.1:$cliPort" $cliData
        $url = "http://127.0.0.1:$cliPort"
        $now = [DateTime]::UtcNow.ToString("o")
        $runId = "acceptance-cli-run"
        Post-Event $url $token @{
            version = 1; event_id = "cli-start"; run_id = $runId; type = "run.started"
            timestamp = $now; message = "CLI acceptance run"
            progress = @{ current = 0; total = 4; unit = "steps" }
        } | Out-Null
        Post-Event $url $token @{
            version = 1; event_id = "cli-progress"; run_id = $runId; type = "progress.updated"
            timestamp = $now; message = "Halfway"; progress = @{ current = 2; total = 4; unit = "steps" }
        } | Out-Null
        Post-Event $url $token @{
            version = 1; event_id = "cli-done"; run_id = $runId; type = "run.completed"
            timestamp = $now; message = "CLI acceptance done"
            progress = @{ current = 4; total = 4; unit = "steps" }
        } | Out-Null

        $runs = (& $cli runs --json | Out-String | ConvertFrom-Json)
        Assert-True ($runs.runs.Count -eq 1) "CLI runs returned $($runs.runs.Count)"
        Assert-True ($runs.runs[0].status -eq "completed") "CLI run status was $($runs.runs[0].status)"
        $single = (& $cli run $runId --json | Out-String | ConvertFrom-Json)
        Assert-True ($single.title -eq "CLI acceptance run") "CLI run title was $($single.title)"
        $events = (& $cli events $runId --json --limit 2 | Out-String | ConvertFrom-Json)
        Assert-True ($events.total -eq 3) "CLI events total was $($events.total)"
        Assert-True ($events.events.Count -eq 2) "CLI event limit was not applied"
        Assert-True ($events.truncated -eq $true) "CLI did not mark truncated output"
        Assert-True ($events.events[-1].type -eq "run.completed") "CLI events tail was wrong"
        $newer = (& $cli events $runId --json --since-seq 1 | Out-String | ConvertFrom-Json)
        Assert-True ($newer.total -eq 2) "CLI --since-seq total was $($newer.total)"
        $human = (& $cli runs | Out-String)
        Assert-True ($human.Contains("CLI acceptance run")) "CLI human output missing title"
        $filtered = (& $cli runs --json --status running | Out-String | ConvertFrom-Json)
        Assert-True ($filtered.runs.Count -eq 0) "CLI status filter returned runs"

        # The bundled SDK copies must be directly usable by generated programs.
        $env:PYTHONPATH = Join-Path $artifact "sdk\python"
        $pythonSmoke = Join-Path $Root "target\acceptance\installed-python-sdk-smoke.py"
        $pythonSource = @'
from iprogress import with_run

with with_run("Installed Python SDK smoke", total=2, unit="steps") as run:
    run.progress(1, 2, "steps")
    run.progress(2, 2, "steps")
'@
        [System.IO.File]::WriteAllText($pythonSmoke, $pythonSource, (New-Object System.Text.UTF8Encoding($false)))
        python $pythonSmoke
        Assert-True ($LASTEXITCODE -eq 0) "bundled Python SDK smoke failed"

        $tsSmoke = Join-Path $Root "target\acceptance\installed-sdk-smoke.mjs"
        $tsDist = (Join-Path $artifact "sdk\typescript\dist\index.js").Replace('\', '/')
        $tsSource = @"
import { withRun } from 'file:///$tsDist';

await withRun({ title: 'Installed TypeScript SDK smoke', total: 2, unit: 'steps' }, async (run) => {
  run.progress(1, 2, 'steps');
  run.progress(2, 2, 'steps');
});
"@
        [System.IO.File]::WriteAllText($tsSmoke, $tsSource, (New-Object System.Text.UTF8Encoding($false)))
        node $tsSmoke
        Assert-True ($LASTEXITCODE -eq 0) "bundled TypeScript SDK smoke failed"
        $allRuns = (& $cli runs --json | Out-String | ConvertFrom-Json)
        Assert-True ($allRuns.runs.Count -eq 3) "bundled SDK runs were not reported"
        Write-Host "bundled TypeScript/Python SDK wrappers verified"

        $previous = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & $cli run does-not-exist --json 2>$null | Out-Null
        $missingExit = $LASTEXITCODE
        $ErrorActionPreference = $previous
        Assert-True ($missingExit -ne 0) "CLI unknown run should fail"
        Write-Host "CLI auto-start, JSON output, filters and failures verified ($cliPort)"
    } finally {
        Stop-TestService $cliData
    }
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    & $cli runs --json --no-start 2>$null | Out-Null
    $noStartExit = $LASTEXITCODE
    $ErrorActionPreference = $previous
    Assert-True ($noStartExit -ne 0) "CLI --no-start should fail when the service is stopped"

    if ($IncludeViewer) {
        Write-Step "Viewer, UI lease and persistent window"
        Assert-True (-not (Get-Process iprogress-viewer -ErrorAction SilentlyContinue)) `
            "close the existing iProgress viewer before running -IncludeViewer"
        $viewerPort = Get-FreePort
        $viewerData = Join-Path $Root "target\acceptance\viewer"
        Remove-Item -Recurse -Force $viewerData -ErrorAction SilentlyContinue
        $viewerDaemon = Start-TestDaemon $viewerData $viewerPort $true
        try {
            $viewerToken = Wait-Health "http://127.0.0.1:$viewerPort" $viewerData
            $url = "http://127.0.0.1:$viewerPort"
            $now = [DateTime]::UtcNow.ToString("o")
            $runId = "acceptance-viewer-run"
            Post-Event $url $viewerToken @{
                version = 1; event_id = "viewer-start"; run_id = $runId; type = "run.started"
                timestamp = $now; message = "Viewer acceptance run"
                progress = @{ current = 3; total = 20; unit = "steps" }
            } | Out-Null

            $process = Wait-Viewer $true 8000
            Write-Host "viewer started (pid $($process.Id))"

            Post-Lease $url $viewerToken @{
                host = "acceptance"; client_id = "lease"; ttl_seconds = 2
            } | Out-Null
            Wait-Viewer $false 5000 | Out-Null
            Write-Host "viewer closed while a host lease was active"

            Wait-Viewer $true 8000 | Out-Null
            Write-Host "viewer returned after the lease expired"

            Post-Event $url $viewerToken @{
                version = 1; event_id = "viewer-progress"; run_id = $runId; type = "progress.updated"
                timestamp = [DateTime]::UtcNow.ToString("o"); message = "Halfway through the acceptance run"
                progress = @{ current = 10; total = 20; unit = "steps" }
            } | Out-Null
            Start-Sleep -Seconds 2

            Write-Host "viewer will remain open after completion; observing for $ViewerObserveSeconds second(s)"
            Post-Event $url $viewerToken @{
                version = 1; event_id = "viewer-done"; run_id = $runId; type = "run.completed"
                timestamp = [DateTime]::UtcNow.ToString("o"); message = "Viewer acceptance done"
                progress = @{ current = 20; total = 20; unit = "steps" }
            } | Out-Null
            Start-Sleep -Seconds $ViewerObserveSeconds
            $stillOpen = Wait-Viewer $true 1500
            Assert-True ($null -ne $stillOpen) "viewer exited without the user closing it"
            Write-Host "viewer stayed open for $ViewerObserveSeconds second(s) after completion"

            $open = Get-Process iprogress-viewer -ErrorAction SilentlyContinue | Select-Object -First 1
            Assert-True ($null -ne $open) "viewer process disappeared before close test"
            $closeRequested = $open.CloseMainWindow()
            Assert-True $closeRequested "could not send a window close request to the viewer"
            Wait-Viewer $false 5000 | Out-Null
            Write-Host "viewer exited after the user close request"
        } finally {
            Stop-Process -Id $viewerDaemon.Id -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 300
            Get-Process iprogress-viewer -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        }
    }

    Write-Host ""
    Write-Host "ACCEPTANCE PASSED" -ForegroundColor Green
    if (-not $IncludeViewer) {
        Write-Host "Run '.\scripts\acceptance.ps1 -IncludeViewer' to verify the on-screen viewer."
    }
    exit 0
} catch {
    Write-Host ""
    Write-Host "ACCEPTANCE FAILED: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
