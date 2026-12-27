# The PowerShell side of the tests. Runs cases.json and keeps each database for official.py, which
# compares it with the official task, then checks what only PowerShell can show.
#   tests/run.ps1 -Out <empty directory>
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$utf8 = New-Object Text.UTF8Encoding $false
$root = Split-Path $PSScriptRoot
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
Import-Module "$root/src/TaskwarriorPowerShell.psd1" -Force
[void][IO.Directory]::CreateDirectory($Out)
[IO.File]::WriteAllText("$Out/taskrc", '')
$env:TASKRC = "$Out/taskrc"
$failures = New-Object 'System.Collections.Generic.List[string]'

function Assert($Condition, [string]$What) {
    if (-not $Condition) { $failures.Add($What); Write-Host "FAIL: $What" }
}

function Query([string]$Sql) {
    $db = New-Object TaskwarriorPowerShell.Sqlite "$env:TASKDATA/taskchampion.sqlite3"
    try { , $db.Query($Sql) } finally { $db.Dispose() }
}

# {u:1} is the start of the uuid of the Task with ID 1, and {U:1} all of it.
function Expand-Step($Step) {
    foreach ($argument in $Step) {
        [regex]::Replace($argument, '\{([uU]):(\d+)\}', {
                param($match)
                $uuid = (Query "select uuid from working_set where id = $($match.Groups[2].Value)")[0][0]
                if ($match.Groups[1].Value -ceq 'u') { $uuid.Substring(0, 8) } else { $uuid }
            })
    }
}

# Assigned first, since Windows PowerShell 5.1 passes a JSON array down the pipeline as one object.
$cases = [IO.File]::ReadAllText("$PSScriptRoot/cases.json") | ConvertFrom-Json
foreach ($case in $cases) {
    Write-Host "== $($case.name)"
    $env:TASKDATA = "$Out/$($case.name)"
    [void][IO.Directory]::CreateDirectory($env:TASKDATA)
    if ($case.fixture) { Copy-Item "$PSScriptRoot/fixtures/taskchampion.sqlite3" $env:TASKDATA }
    $start = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $codes = @(foreach ($step in $case.steps) {
            $arguments = @(Expand-Step $step)
            $null = task rc.confirmation=off @arguments
            $LASTEXITCODE
        })
    $export = @(task export) -join "`n"
    [IO.File]::WriteAllText("$env:TASKDATA/export.json", $export, $utf8)
    [IO.File]::WriteAllText("$env:TASKDATA/result.json", "{`"start`":$start,`"codes`":[$($codes -join ',')]}", $utf8)
}

Write-Host '== refused, and nothing written'
$env:TASKDATA = "$Out/powershell-only"
$null = task add kept
$before = (Query 'select data from operations').Count
foreach ($line in @(
        'add x due:later', 'add x due:2027-1-5', 'add x due:3D', 'add x due:now+3d', 'add x due:1799074800',
        'add x recur:daily', 'add x status:completed', 'add x entry:today', 'add x description:y', 'add x limit:1',
        'add x due.before:today', 'add x /a/b/', '1 modify /a/b/', 'done', '+tag done', 'project:x export', '1',
        'undo now', '1 modify uuid:x')) {
    $arguments = $line.Split(' ')
    $null = task @arguments
    Assert ($LASTEXITCODE -eq 2) "'$line' exited $LASTEXITCODE, not 2"
}
Assert ((Query 'select data from operations').Count -eq $before) 'a refused command wrote operations'

Write-Host '== typed at a prompt, as PowerShell passes it on'
$env:TASKDATA = "$Out/typed"
$null = task add -- due:today +notag
$null = task add 007 00123456 1e3 2kb 0x10 depends:1
$null = task add a,b -x:y 1,2
$null = task 1,2 start
Assert ($LASTEXITCODE -eq 0) "'task 1,2 start' exited $LASTEXITCODE"
$null = task 1 modify -- project:x -y
$descriptions = (Query "select json_extract(t.data, '$.description') from working_set w join tasks t on t.uuid = w.uuid order by w.id") |
    ForEach-Object { $_[0] }
Assert ($descriptions[0] -ceq 'project:x -y') "-- was lost: $($descriptions[0])"
Assert ($descriptions[1] -ceq '007 00123456 1e3 2kb 0x10') "numbers changed: $($descriptions[1])"
Assert ($descriptions[2] -ceq 'a,b -x: y 1,2') "commas changed: $($descriptions[2])"

Write-Host '== a database from a newer version'
foreach ($version in '0, minor = 3', '1, minor = 0') {
    $env:TASKDATA = "$Out/newer"
    $null = task add x
    $null = Query "update version set major = $version"
    $null = task export
    Assert ($LASTEXITCODE -eq 2) "version $version was not refused"
    Remove-Item -Recurse -Force $env:TASKDATA
}

Write-Host '== where the database is'
$env:TASKDATA = $null
[IO.File]::WriteAllText("$Out/taskrc", "# comment`ndata.location=$Out/from-taskrc  # another`n")
$null = task add x
Assert (Test-Path "$Out/from-taskrc/taskchampion.sqlite3") 'data.location of the taskrc was not used'
$null = task "rc.data.location=$Out/from-argument" add x
Assert (Test-Path "$Out/from-argument/taskchampion.sqlite3") 'rc.data.location was not used'
[IO.File]::WriteAllText("$Out/taskrc", '')

Write-Host '== src/task.ps1, as another program runs it'
$env:TASKDATA = "$Out/entry"
$shell = (Get-Process -Id $PID).Path
$korean = $cases[0].steps[0][2].Substring(8) # a project name outside ASCII
function Run([string]$Arguments) {
    [IO.File]::WriteAllText("$Out/stdin", '')
    $process = Start-Process $shell "-NoProfile -NonInteractive -File `"$root/src/task.ps1`" $Arguments" -Wait -PassThru -NoNewWindow `
        -RedirectStandardInput "$Out/stdin" -RedirectStandardOutput "$Out/stdout" -RedirectStandardError "$Out/stderr"
    @{ Code = $process.ExitCode; Out = [IO.File]::ReadAllText("$Out/stdout", $utf8); Error = [IO.File]::ReadAllText("$Out/stderr", $utf8) }
}
$long = 'long ' * 60
$said = Run "add $long project:$korean -- due:today"
Assert ($said.Code -eq 0 -and $said.Out.Trim() -ceq 'Created task 1.') "add: $($said.Code) $($said.Out) $($said.Error)"
$said = Run 'export'
Assert ($said.Out.Contains("`"project`":`"$korean`"")) "export is not UTF-8: $($said.Out)"
Assert (@($said.Out.Trim() -split "`n").Count -eq 3) "export wrapped a line: $($said.Out)"
Assert (($said.Out | ConvertFrom-Json).description -ceq "$($long.Trim()) due:today") "export: $($said.Out)"
$said = Run '9 done'
Assert ($said.Code -eq 1 -and $said.Error.Trim() -ceq 'No tasks specified.') "9 done: $($said.Code) $($said.Error)"
$said = Run 'add x due:later'
Assert ($said.Code -eq 2 -and $said.Error.Contains('not a supported date') -and -not $said.Out) "error: $($said.Code) $($said.Error)"
$said = Run '1 delete'
Assert ($said.Code -eq 1 -and $said.Error.Contains('Input is redirected')) "delete with redirected input: $($said.Code) $($said.Error)"
Assert ((Run 'export').Out.Contains('"status":"pending"')) 'delete went ahead with redirected input'
$said = Run 'rc.confirmation=0 1 delete'
Assert ($said.Code -eq 0 -and (Run 'export').Out.Contains('"status":"deleted"')) "delete: $($said.Code) $($said.Error)"

$library = [TaskwarriorPowerShell.Sqlite].Assembly.Location
Write-Host "PowerShell $($PSVersionTable.PSVersion), SQLite calls from '$library'"
if ($env:OS -eq 'Windows_NT' -and (Test-Path "$root/src/TaskwarriorPowerShell.dll")) {
    Assert ($library -like '*TaskwarriorPowerShell.dll') 'the compiled library was not loaded'
}
if ($failures.Count) { throw "$($failures.Count) failures" }
Write-Host 'passed'
exit 0
