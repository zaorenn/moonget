# Installs an app as a person would, opens it, updates it while it is open and removes it, and stops
# at the first thing that is not as it should be. For a clean machine (the build's runner): it
# refuses to run where the app is installed already.
#   pwsh kit/try.ps1 -Setup dist/out/MoonFiles_1.4.0_x64-setup.exe      (in the folder of foolmoon.json)
param([Parameter(Mandatory)][string]$Setup, [string[]]$Open = @(), [int]$Seconds = 12)
$ErrorActionPreference = 'Stop'
$app = Get-Content foolmoon.json -Raw | ConvertFrom-Json
$Setup = (Resolve-Path $Setup).Path
$dir = Join-Path $env:LOCALAPPDATA "FoolMoon\$($app.dir)"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FoolMoon.$($app.id)"
$lnk = Join-Path ([Environment]::GetFolderPath('Programs')) "FoolMoon\$($app.name).lnk"
function Must($what, $ok) { if (-not $ok) { throw "NOT: $what" }; "ok  $what" }
# (not Start-Process -Wait: that waits for everything the installer started as well, and an update starts the app's background
# parts again, so it never came back)
function Run($exe) {
  $r = Start-Process $exe -ArgumentList '/S' -PassThru
  $null = $r.Handle
  if (-not $r.WaitForExit(180000)) { throw "NOT: $(Split-Path $exe -Leaf) comes to an end within three minutes" }
  $r.ExitCode
}
if ((Test-Path $dir) -or (Test-Path $key)) { throw "$($app.name) is installed here; this test is for a clean machine." }

Must 'installs' ((Run $Setup) -eq 0)
$exe = Join-Path $dir $app.exe
Must 'its program is there' (Test-Path $exe)
Must 'Windows lists it' ((Get-ItemProperty $key).DisplayName -eq $app.name)
$id = (New-Object -ComObject Shell.Application).Namespace((Split-Path $lnk)).ParseName((Split-Path $lnk -Leaf)).ExtendedProperty('System.AppUserModel.ID')
Must "the Start menu has it under its id ($id)" ($id -like 'FoolMoon.*')

$p = if ($Open) { Start-Process $exe -ArgumentList $Open -PassThru } else { Start-Process $exe -PassThru }
Start-Sleep $Seconds
Must 'it opens and stays open' (-not $p.HasExited)
$p.Refresh(); "    {0:n0} MB of its own memory, {1:n2} s of processor time" -f ($p.PrivateMemorySize64 / 1MB), $p.TotalProcessorTime.TotalSeconds

Must 'updates while it is open' ((Run $Setup) -eq 0)
Must 'it closed by itself for that' $p.HasExited
'a file of mine' | Set-Content (Join-Path $dir 'mine.txt')
# (the uninstaller goes on in a copy of itself, so its own end says nothing yet; its program is the last thing to go)
$null = Run (Join-Path $dir 'uninstall.exe')
for ($i = 0; $i -lt 240 -and (Test-Path (Join-Path $dir 'uninstall.exe')); $i++) { Start-Sleep -Milliseconds 250 }
Must 'is removed' (-not (Test-Path (Join-Path $dir 'uninstall.exe')))
Must 'leaves only what is not its own' ((Get-ChildItem $dir -Recurse -File).Name -join ',' -eq 'mine.txt')
Must 'Windows no longer lists it' (-not (Test-Path $key))
Must 'nor does the Start menu' (-not (Test-Path $lnk))
Remove-Item $dir -Recurse -Force
