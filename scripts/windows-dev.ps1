# Run as the desktop user. Task Scheduler supplies the interactive token.
param(
    [Parameter(Mandatory)]
    [ValidateSet('setup','run','start','stop','restart','build','test','update','logs','status','service-status','service-restart','helper-start','deploy')]
    [string]$Action,
    [string]$Checkout = "$env:USERPROFILE\code\arelius"
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $Checkout
$dev = "$env:LOCALAPPDATA\Arelius-Rex-Dev"
$config = "$dev\arelius.toml"
$exe = "$dev\arelius.exe"
$task = 'Arelius Dev'
$log = "$dev\agent.log"
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()

function Get-DevTask {
    $job = Get-ScheduledTask -TaskPath '\' -TaskName $task
    if ($job.Description -ne 'Arelius interactive development agent' -or
        $job.Principal.RunLevel -ne 'Limited' -or $job.Principal.LogonType -ne 'Interactive') {
        throw "Unexpected task: $task"
    }
    $job
}

function Show-Status {
    Get-ScheduledTask -TaskName 'Arelius*' | Format-Table TaskName,State
    Get-Process arelius -ErrorAction SilentlyContinue | Format-Table Id,SessionId,Path
    Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -ErrorAction SilentlyContinue |
        Where-Object LocalPort -in 7810,7811 | Format-Table LocalPort,OwningProcess
    if ((Get-DevTask).State -eq 'Running') {
        Show-Agent $exe $config
    }
}

function Show-Agent($binary, $path) {
    $rows = & $binary --config $path status | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Agent health check failed' }
    $agent = @($rows)[0].host
    $agent | Format-List name,agent_id,version
    $agent.capabilities | Format-List input,input_unavailable
}

function Stop-Dev {
    $job = Get-DevTask
    if ($job.State -eq 'Running') { $job | Stop-ScheduledTask }
    # Task Scheduler may end only the PowerShell log wrapper.
    $listener = Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 7811 -ErrorAction SilentlyContinue
    if ($listener) {
        $process = Get-Process -Id $listener.OwningProcess -ErrorAction SilentlyContinue
        if ($process) {
            if ($process.Path -ne $exe -or $process.SessionId -eq 0) { throw 'Unexpected listener on 7811' }
            Stop-Process -InputObject $process
        }
    }
    for ($i=0; $i -lt 20; $i++) {
        $running = Get-Process arelius -ErrorAction SilentlyContinue | Where-Object Path -eq $exe
        if (!$running -and (Get-DevTask).State -ne 'Running') { return }
        Start-Sleep -Milliseconds 250
    }
    throw 'Dev task did not stop. Check status before continuing.'
}

function Start-Dev {
    $job = Get-DevTask
    if ($job.State -ne 'Running') {
        if (Get-NetTCPConnection -State Listen -LocalPort 7811 -ErrorAction SilentlyContinue) {
            throw 'Port 7811 is in use. Check status.'
        }
        $job | Start-ScheduledTask
    }
    for ($i=0; $i -lt 20; $i++) {
        $listener = Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 7811 -ErrorAction SilentlyContinue
        if ($listener) {
            $process = Get-Process -Id $listener.OwningProcess
            if ($process.SessionId -eq 0 -or $process.Path -ne $exe) { throw 'Unexpected dev listener' }
            Show-Status
            return
        }
        Start-Sleep -Milliseconds 250
    }
    throw 'Dev agent did not start. Check dev logs and sign in locally.'
}

function Build-Agent([switch]$Release) {
    $env:Path = "$env:APPDATA\fnm\node-versions\v24.11.1\installation;$env:Path"
    pnpm.cmd install --frozen-lockfile
    if ($LASTEXITCODE) { throw 'pnpm install failed' }
    if ($Release) {
        cargo +stable build --release --locked
        $output = 'target/release/dist'
    } else {
        cargo +stable build --locked
        $output = 'target/debug/dist'
    }
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    pnpm.cmd run build --outDir $output
    if ($LASTEXITCODE) { throw 'Web build failed' }
    if (!$Release) {
        $running = (Get-DevTask).State -eq 'Running'
        Stop-Dev
        Copy-Item .\target\debug\arelius.exe -Destination $exe -Force
        if ($running) { Start-Dev }
    }
}

switch ($Action) {
    'setup' {
        if (!(Test-Path $config)) { throw "Missing dev config: $config" }
        if (Get-ScheduledTask -TaskName 'Arelius*' | Where-Object TaskName -eq $task) {
            Get-DevTask | Format-Table TaskName,State
            return
        }
        $argsString = "-NoProfile -NonInteractive -WindowStyle Hidden -File `"$PSCommandPath`" run -Checkout `"$Checkout`""
        $launch = New-ScheduledTaskAction -Execute "$PSHOME\powershell.exe" -Argument $argsString -WorkingDirectory $Checkout
        $user = New-ScheduledTaskPrincipal -UserId $identity.Name -LogonType Interactive -RunLevel Limited
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
        Register-ScheduledTask -TaskName $task -Action $launch -Principal $user -Settings $settings -Description 'Arelius interactive development agent'
    }
    'run' {
        if ([Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) { throw 'Use start from Rex.' }
        if (!(Select-String -Quiet -LiteralPath $config -Pattern '^bind\s*=\s*"127\.0\.0\.1:7811"\s*$')) {
            throw 'Expected loopback port 7811 in dev config'
        }
        "Started $(Get-Date -Format o)" | Out-File $log
        $ErrorActionPreference = 'Continue'
        & $exe --config $config serve --web "$Checkout\target\debug\dist" >> $log 2>&1
        exit $LASTEXITCODE
    }
    'start' { Start-Dev }
    'stop' { Stop-Dev }
    'restart' { Stop-Dev; Start-Dev }
    'logs' { Get-Content -LiteralPath $log -Tail 30 }
    'status' { Show-Status }
    'test' { cargo +stable test --locked; exit $LASTEXITCODE }
    'build' { Build-Agent }
    'update' {
        if (git status --porcelain) { throw 'Checkout has local changes' }
        $env:GIT_TERMINAL_PROMPT = '0'
        git pull --ff-only
        if ($LASTEXITCODE) { throw 'Git pull failed' }
        Build-Agent
    }
    'service-status' {
        $installed = "$env:ProgramFiles\Arelius\arelius.exe"
        & $installed service-status
        if ($LASTEXITCODE) { throw 'Service diagnostics failed' }
        Show-Agent $installed "$env:LOCALAPPDATA\Arelius\arelius.toml"
    }
    'service-restart' { Restart-Service Arelius; Get-Service Arelius }
    'helper-start' { Start-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\' }
    'deploy' {
        Build-Agent -Release
        Write-Output 'Release staged. Approve the upgrade locally in administrator PowerShell:'
        Write-Output "& `"$PSScriptRoot\windows-install.ps1`" -Upgrade"
    }
}
