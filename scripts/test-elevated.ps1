# Checks the parts that need administrator rights: installing the sensor reader, moving away from
# the old elevated autostart, and removing everything again. Changes scheduled tasks and
# Program Files, so it refuses to run anywhere but on a throwaway CI machine.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Only for GitHub Actions.' }

$sensor = Join-Path $env:ProgramFiles 'PulseBar\PulseBarSensor.exe'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" }; Write-Host "ok   $what" }
function Task($name) { Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue }
function Invoke-App($arg) { (Start-Process $Exe -ArgumentList $arg -PassThru -Wait).ExitCode }
function Test-Host {
    cargo test --lib --locked --manifest-path src-tauri/Cargo.toml -- --ignored --exact sensor_host::tests::installed_host_answers --nocapture
    $LASTEXITCODE -eq 0
}

Write-Host '== install'
Assert ((Invoke-App '--install-sensor') -eq 0) 'install exits with 0'
Assert ((Get-FileHash $sensor).Hash -eq (Get-FileHash $Exe).Hash) 'reader is copied to Program Files'
$t = Task 'PulseBar_Sensor'
Assert ($t.Actions[0].Execute.Trim('"') -eq $sensor) 'task starts the copy in Program Files'
Assert (-not $t.Settings.DisallowStartIfOnBatteries -and -not $t.Settings.StopIfGoingOnBatteries) 'no battery limits'
Assert ($t.Settings.ExecutionTimeLimit -eq 'PT0S') 'no 72 hour limit'
$writers = (Get-Acl $sensor).Access | Where-Object {
    $_.AccessControlType -eq 'Allow' -and $_.FileSystemRights -match 'Write|Modify|FullControl' -and
    $_.IdentityReference -notmatch 'SYSTEM|Administrators|TrustedInstaller'
}
Assert (-not $writers) 'normal users cannot change the reader'
Assert (Test-Host) 'reader answers the app'
Assert ((Invoke-App '--install-sensor') -eq 0) 'installing again works while it is running'
Assert (Test-Host) 'reader answers after reinstalling'

Write-Host '== remove'
Assert ((Invoke-App '--remove-sensor') -eq 0) 'remove exits with 0'
Assert (-not (Test-Path $sensor) -and -not (Task 'PulseBar_Sensor')) 'file and task are gone'

Write-Host '== move away from the task of version 1.2.5'
schtasks.exe /Create /TN PulseBar_Autostart /TR "`"$Exe`"" /SC ONLOGON /RL HIGHEST /F | Out-Null
Assert ([bool](Task 'PulseBar_Autostart')) 'old task exists'
$p = Start-Process $Exe -PassThru
for ($i = 0; $i -lt 40 -and (Task 'PulseBar_Autostart'); $i++) { Start-Sleep -Milliseconds 500 }
Assert (-not (Task 'PulseBar_Autostart')) 'old elevated task is removed'
Assert ([bool](Task 'PulseBar_Sensor')) 'separate reader is installed'
Assert ((Get-ItemProperty $runKey).PulseBar -eq "`"$Exe`"") 'app starts from the Run key, quoted'
Start-Sleep 3
$left = @(Get-Process | Where-Object { $_.Path -eq $Exe })
Assert ($left.Count -eq 1) "exactly one app is running afterwards (first process $($p.Id), now $($left.Id))"
$left | Stop-Process -Force
Assert ((Invoke-App '--remove-sensor') -eq 0) 'clean up'
Remove-ItemProperty $runKey PulseBar
