# Installs the Leaf bot as a startup scheduled task (SYSTEM, restarts on failure). Run as administrator.
$ErrorActionPreference = 'Stop'
$root = 'C:\LeafBot'
$act = New-ScheduledTaskAction -Execute "$root\venv\Scripts\python.exe" -Argument '-u bot.py' -WorkingDirectory $root
$trg = New-ScheduledTaskTrigger -AtStartup
$set = New-ScheduledTaskSettingsSet -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
  -ExecutionTimeLimit ([TimeSpan]::Zero) -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
  -MultipleInstances IgnoreNew
$pri = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
Unregister-ScheduledTask -TaskName LeafBot -Confirm:$false -ErrorAction SilentlyContinue
Register-ScheduledTask -TaskName LeafBot -Action $act -Trigger $trg -Settings $set -Principal $pri | Out-Null
Start-ScheduledTask -TaskName LeafBot
Get-ScheduledTask -TaskName LeafBot | Select-Object TaskName, State
