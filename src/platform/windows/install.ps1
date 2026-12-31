# The virtual service account needs only traverse checking and access to its
# private, pre-checked data directory. Leave executable and UI ACLs untouched.
& "$env:SystemRoot\System32\sc.exe" privs Arelius SeChangeNotifyPrivilege
if ($LASTEXITCODE) { throw 'Cannot restrict service privileges' }
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute $env:ARELIUS_EXE -Argument 'desktop'
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 20 -RestartInterval (New-TimeSpan -Minutes 1) `
    -MultipleInstances IgnoreNew
$key = 'HKLM:\SYSTEM\CurrentControlSet\Services\Arelius'
New-ItemProperty -LiteralPath $key -Name AreliusData -Value $env:ARELIUS_DATA -PropertyType String | Out-Null
& "$env:SystemRoot\System32\icacls.exe" $env:ARELIUS_DATA /grant 'NT SERVICE\Arelius:(OI)(CI)M'
if ($LASTEXITCODE) { throw 'Cannot grant access to the agent data directory' }
try {
    Register-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\' -Action $action `
        -Trigger $trigger -Principal $principal -Settings $settings | Out-Null
} catch {
    & "$env:SystemRoot\System32\icacls.exe" $env:ARELIUS_DATA /remove:g 'NT SERVICE\Arelius'
    throw
}
