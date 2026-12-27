# Installs from a local server, as a user would, and looks at what is left. For CI: it changes the user's PATH.
#   tests/install.ps1 -Exe bin/task.exe -Work <empty directory>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Work)
$ErrorActionPreference = 'Stop'

function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
function Get-UserPath {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
}

[void][IO.Directory]::CreateDirectory($Work)
$asset = Join-Path $Work 'task-windows-x64.exe'
Copy-Item $Exe $asset
$hash = (Get-FileHash $asset).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$asset.sha256", "$hash  task-windows-x64.exe`n")

$program = Join-Path $env:LOCALAPPDATA 'Programs\taskwarrior-powershell\task.exe'
$directory = Split-Path $program
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
$key.SetValue('Path', '%USERPROFILE%\bin;C:\other', 'ExpandString')

$server = Start-Process python -ArgumentList '-m', 'http.server', '8123', '--bind', '127.0.0.1' -WorkingDirectory $Work -PassThru -WindowStyle Hidden
try {
    $from = 'http://127.0.0.1:8123'
    foreach ($try in 1..50) {
        try { [void](Invoke-WebRequest $from -UseBasicParsing); break } catch { Start-Sleep -Milliseconds 200 }
    }
    # As `irm | iex` runs it, with the server in place of the release.
    $script = [IO.File]::ReadAllText("$PSScriptRoot/../install.ps1") -replace "https://github\.com/[^']*", $from
    foreach ($time in 'first', 'second') {
        Invoke-Expression $script
        Assert ((Get-FileHash $program).Hash -eq $hash) "the $time run installed another file"
        Assert ((Get-UserPath) -ceq "%USERPROFILE%\bin;C:\other;$directory") "PATH after the $time run: $(Get-UserPath)"
    }
    Assert ((Get-Command task).Source -eq $program) 'task is not found in this session'

    $env:TASKDATA = Join-Path $Work 'data'
    [void](task add 'installed')
    Assert ((task export | ConvertFrom-Json).description -eq 'installed') 'the installed task does not work'

    [IO.File]::WriteAllText("$asset.sha256", ('0' * 64))
    $refused = $false
    try { Invoke-Expression $script } catch { $refused = $_.Exception.Message -match 'checksum' }
    Assert $refused 'a wrong checksum was accepted'
    Assert ((Get-FileHash $program).Hash -eq $hash) 'a wrong checksum replaced the program'
    Assert (@(Get-ChildItem $directory).Count -eq 1) 'the download was left behind'
}
finally { Stop-Process -Id $server.Id }
'passed'
