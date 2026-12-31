# Run in an administrator PowerShell window as the desktop user.
[CmdletBinding()]
param(
    [string]$Checkout = "$env:USERPROFILE\code\arelius",
    [switch]$Upgrade,
    [switch]$Check
)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if (!$Check -and !$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run as administrator under the account that uses the desktop.'
}
$release = "$Checkout\target\release"
$app = "$env:ProgramFiles\Arelius"
$data = "$env:LOCALAPPDATA\Arelius"
$config = "$data\arelius.toml"
$exe = "$app\arelius.exe"
$source = "$release\arelius.exe"
$task = 'Arelius Desktop'
$sc = "$env:SystemRoot\System32\sc.exe"
$files = 'arelius.toml','arelius.sqlite3','arelius.sqlite3.key'
$old = $null
$service = Get-Service -Name Arelius -ErrorAction SilentlyContinue
$helper = Get-ScheduledTask -TaskName 'Arelius*' | Where-Object TaskName -eq $task
foreach ($file in @($source, "$release\dist\index.html")) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file" }
}
if ($Upgrade) {
    if (!$service -or !$helper -or !(Test-Path $exe) -or !(Test-Path $config) -or
        $helper.Actions.Execute -ne $exe) { throw 'Expected the existing managed service and desktop task' }
} else {
    if ($service -or $helper -or (Test-Path $app) -or (Test-Path $data)) {
        throw 'An installation or destination already exists. Inspect it before continuing.'
    }
    foreach ($file in $files) {
        if (!(Test-Path -LiteralPath "$Checkout\$file" -PathType Leaf)) { throw "Missing $file" }
    }
    if (!(Select-String -Quiet -LiteralPath "$Checkout\arelius.toml" -Pattern '^bind\s*=\s*"127\.0\.0\.1:7810"\s*$')) {
        throw 'Expected the original loopback port 7810 config'
    }
    $listener = Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort 7810 -ErrorAction SilentlyContinue
    if ($listener) {
        $old = Get-Process -Id $listener.OwningProcess
        $command = (Get-CimInstance Win32_Process -Filter "ProcessId=$($old.Id)").CommandLine
        if ($old.Path -ne "$Checkout\target\debug\arelius.exe" -or
            $command -notmatch 'arelius\.exe"? (?:--config \.\\arelius\.toml )?serve$') {
            throw 'Unexpected listener on port 7810. Stop the old agent manually.'
        }
    }
}
Write-Host "Desktop user: $($identity.Name)"
Write-Host "Release SHA256: $((Get-FileHash -LiteralPath $source).Hash)"
if ($Check) { return }

function Grant-ServiceControl {
    # Grant only query status, enumerate dependents, start and stop on Arelius.
    $acl = (& $sc sdshow Arelius | Out-String).Trim()
    if ($LASTEXITCODE -or !$acl.StartsWith('D:')) { throw 'Could not read service permissions' }
    $ace = "(A;;LCSWRPWP;;;$($identity.User.Value))"
    if (!$acl.Contains($ace)) {
        $end = $acl.IndexOf('S:')
        if ($end -lt 0) { $end = $acl.Length }
        & $sc sdset Arelius $acl.Insert($end, $ace)
        if ($LASTEXITCODE) { throw 'Could not grant service start/stop access' }
    }
}

if (!$Upgrade) {
    New-Item -ItemType Directory -Path $app | Out-Null
    New-Item -ItemType Directory -Path $data | Out-Null
    Copy-Item -LiteralPath $source -Destination $exe
    Copy-Item -LiteralPath "$release\dist" -Destination "$app\dist" -Recurse
    if ($old) {
        Stop-Process -InputObject $old
        if (!$old.WaitForExit(10000)) { throw 'Old agent did not stop' }
    }
    # Keep the stopped checkout's original data together as a fallback.
    foreach ($file in $files) {
        Copy-Item -LiteralPath "$Checkout\$file" -Destination "$data\$file"
    }
    & $exe --config $config install --web "$app\dist"
    if ($LASTEXITCODE) { throw 'Installation failed. Check service-status before retrying.' }
    Grant-ServiceControl
} else {
    # Stage on the destination volume before interrupting either process.
    $id = [guid]::NewGuid().ToString()
    $backup = "$app\previous-$id"
    $stage = "$app\staging-$id"
    New-Item -ItemType Directory -Path $backup | Out-Null
    New-Item -ItemType Directory -Path $stage | Out-Null
    Copy-Item -LiteralPath $source,"$release\dist" -Destination $stage -Recurse
    $replaced = $false
    try {
        Stop-ScheduledTask -InputObject $helper
        Stop-Service Arelius
        # Both stop requests can return while the old image is still mapped.
        # Ignore the separate dev executable and never kill unrelated processes.
        $deadline = [DateTime]::UtcNow.AddSeconds(15)
        while (Get-Process -Name arelius -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
            if ([DateTime]::UtcNow -ge $deadline) { throw 'Installed executable is still in use' }
            Start-Sleep -Milliseconds 200
        }
        [IO.File]::Replace("$stage\arelius.exe", $exe, "$backup\arelius.exe")
        $replaced = $true
        Move-Item -LiteralPath "$app\dist" -Destination $backup
        Move-Item -LiteralPath "$stage\dist" -Destination $app
        Start-Service Arelius
    } catch {
        if ($replaced) {
            [IO.File]::Replace("$backup\arelius.exe", $exe, "$stage\failed.exe")
            if (Test-Path "$backup\dist") {
                if (Test-Path "$app\dist") { Move-Item -LiteralPath "$app\dist" -Destination $stage }
                Move-Item -LiteralPath "$backup\dist" -Destination $app
            }
        }
        throw
    } finally {
        try {
            if ((Get-Service Arelius).Status -eq 'Stopped') { Start-Service Arelius }
        } finally {
            Start-ScheduledTask -InputObject $helper
        }
    }
    Remove-Item -LiteralPath $stage
    Write-Host "Previous version saved in $backup"
}
& $exe service-status
if ($LASTEXITCODE) { throw 'Check service and task status' }
Write-Host 'Arelius installed. Leave the dev task separate on port 7811.'
