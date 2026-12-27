# The Windows side of the tests. Runs cases.json through task.exe and keeps each database for
# official.py, which compares it with the official task. Then it checks what only Windows can show.
#   tests/run.ps1 -Exe <task.exe> -Out <empty directory>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$utf8 = New-Object Text.UTF8Encoding $false
$Exe = (Resolve-Path $Exe).Path
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
[void][IO.Directory]::CreateDirectory($Out)
[IO.File]::WriteAllText("$Out/taskrc", '')
$env:TASKRC = "$Out/taskrc"
[Console]::OutputEncoding = $utf8
$failures = New-Object 'System.Collections.Generic.List[string]'

function Assert($Condition, [string]$What) {
    if (-not $Condition) { $failures.Add($What); Write-Host "FAIL: $What" }
}

# Starts task.exe with exactly these arguments. What the shell itself would make of them is in
# quoting.ps1, and Windows PowerShell 5.1 cannot pass every one of them.
function Invoke-Exe([string[]]$Arguments) {
    $start = New-Object Diagnostics.ProcessStartInfo $Exe
    $start.Arguments = ($Arguments | ForEach-Object { '"' + ($_ -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"' }) -join ' '
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = $start.StandardErrorEncoding = $utf8
    $process = [Diagnostics.Process]::Start($start)
    $process.StandardInput.Close()
    $errors = $process.StandardError.ReadToEndAsync()
    $output = $process.StandardOutput.ReadToEnd()
    $process.WaitForExit()
    @{ Code = $process.ExitCode; Out = $output; Error = $errors.Result }
}

# The report of each case, which official.py compares. Only columns that do not count from now.
$report = 'rc.gc=0', 'rc.defaultwidth=100', 'rc.detection=off', 'rc.report.next.labels=ID,UUID,Project,Tags,Description,U',
    'rc.report.next.columns=id,uuid.short,project,tags,description,urgency.integer', 'limit:0', 'next'

# {u:1} is the start of the uuid of the Task with ID 1, and {U:1} all of it.
function Expand-Step($Step) {
    foreach ($argument in $Step) {
        [regex]::Replace($argument, '\{([uU]):(\d+)\}', {
                param($match)
                $tasks = (Invoke-Exe 'rc.gc=0', $match.Groups[2].Value, 'export').Out | ConvertFrom-Json
                if ($match.Groups[1].Value -ceq 'u') { $tasks.uuid.Substring(0, 8) } else { $tasks.uuid }
            })
    }
}

# Assigned first, since Windows PowerShell 5.1 passes a JSON array down the pipeline as one object.
$cases = [IO.File]::ReadAllText("$PSScriptRoot/cases.json", $utf8) | ConvertFrom-Json
foreach ($case in $cases) {
    Write-Host "== $($case.name)"
    $env:TASKDATA = "$Out/$($case.name)"
    [void][IO.Directory]::CreateDirectory($env:TASKDATA)
    if ($case.fixture) { Copy-Item "$PSScriptRoot/fixtures/taskchampion.sqlite3" $env:TASKDATA }
    $start = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $codes = @(foreach ($step in $case.steps) {
            (Invoke-Exe (@('rc.confirmation=off', 'rc.bulk=0') + @(Expand-Step $step))).Code
        })
    $export = (Invoke-Exe 'export').Out
    [IO.File]::WriteAllText("$env:TASKDATA/export.json", $export, $utf8)
    [IO.File]::WriteAllText("$env:TASKDATA/next.txt", (Invoke-Exe $report).Out, $utf8)
    [IO.File]::WriteAllText("$env:TASKDATA/result.json", "{`"start`":$start,`"codes`":[$($codes -join ',')]}", $utf8)
}

Write-Host '== typed at a prompt, as this shell passes it on'
$korean = -join [char[]](0xD55C, 0xAE00) # Windows PowerShell reads this file in the ANSI code page
$env:TASKDATA = "$Out/typed $korean" # the database directory has a space and Korean in its name
foreach ($page in 437, 949) {
    chcp $page | Out-Null
    [Console]::OutputEncoding = $utf8
    $null = & $Exe add $korean "cp$page" "project:$korean"
    Assert ($LASTEXITCODE -eq 0) "add in code page $page exited $LASTEXITCODE"
}
$null = & $Exe add -- due:today +notag
$null = & $Exe add 007 00123456 1e3 2kb 0x10
$null = & $Exe add a,b -x:y
$null = & $Exe 1,2 start
Assert ($LASTEXITCODE -eq 0) "'task 1,2 start' exited $LASTEXITCODE"
$null = & $Exe 1 modify -- project:x -y
$tasks = (& $Exe export) -join "`n" | ConvertFrom-Json
$said = @($tasks | Sort-Object id | ForEach-Object { $_.description })
Assert ($said[0] -ceq 'project:x -y') "-- was lost: $($said[0])"
Assert ($said[1] -ceq "$korean cp949") "Korean changed: $($said[1])"
Assert ($tasks.project -contains $korean) "Korean project changed: $($tasks.project)"
Assert ($said[2] -ceq 'due:today +notag') "-- was lost by add: $($said[2])"
Assert ($said[3] -ceq '007 00123456 1e3 2kb 0x10') "numbers changed: $($said[3])"
Assert ($said[4] -ceq 'a,b -x:y') "commas or colons changed: $($said[4])"
Assert (@($tasks | Where-Object start).Count -eq 2) 'two Tasks were not started'

function Find([string[]]$Filter) {
    @(((& $Exe rc.gc=0 @Filter export) -join "`n" | ConvertFrom-Json) | ForEach-Object { $_ }).Count
}
Assert ((Find "(project:$korean +ACTIVE)") -eq 2) 'a filter in one argument'
Assert ((Find '(project:', 'or', '+ACTIVE)') -eq (Find '(project: or +ACTIVE)')) 'a filter in several arguments'
Assert ((Find 'rc.regex=0', "description.contains:$korean cp949") -eq 1) 'Korean with a space'
Assert ((Find 'rc.regex=0', 'description.contains:project:x (') -eq 0) 'a parenthesis in a search'
Assert ((Find '!(+ACTIVE)') -eq 3) '! before a parenthesis'

Write-Host '== on a console, which takes UTF-16'
$env:TASKDATA = "$Out/console"
$null = & $Exe add $korean
$screen = "$Out/screen.txt"
[IO.File]::WriteAllText("$Out/console.ps1", @"
Clear-Host
& '$Exe' export
`$size = `$Host.UI.RawUI.BufferSize
`$cells = `$Host.UI.RawUI.GetBufferContents((New-Object Management.Automation.Host.Rectangle 0, 0, (`$size.Width - 1), 20))
`$text = -join (`$cells | Where-Object { "`$(`$_.BufferCellType)" -ne 'Trailing' } | ForEach-Object Character)
[IO.File]::WriteAllText('$screen', `$text)
"@, (New-Object Text.UTF8Encoding $true))
$shell = (Get-Process -Id $PID).Path
Start-Process $shell "-NoProfile -ExecutionPolicy Bypass -File `"$Out/console.ps1`"" -Wait
$shown = if (Test-Path $screen) { [IO.File]::ReadAllText($screen) } else { '' }
# A wide character takes two cells, which may both read as it.
$shown = $shown -replace '([^\x00-\x7F])\1', '$1'
Assert ($shown.Contains("`"description`":`"$korean`"")) "the console shows: $($shown.Trim())"

Write-Host '== ~ is USERPROFILE'
$env:TASKDATA = $null
$userProfile = $env:USERPROFILE
$env:USERPROFILE = "$Out/profile"
$null = & $Exe add x
$env:USERPROFILE = $userProfile
Assert (Test-Path "$Out/profile/.task/taskchampion.sqlite3") '~/.task was not under USERPROFILE'

Write-Host '== context writes the taskrc'
$env:TASKDATA = "$Out/context"
$env:TASKRC = "$Out/context.rc"
[IO.File]::WriteAllText($env:TASKRC, "# $korean`r`nurgency.age.max=10", $utf8)
$null = & $Exe add $korean "project:$korean"
$null = & $Exe add other
$null = & $Exe rc.confirmation=off context define home "project:$korean"
Assert ($LASTEXITCODE -eq 0) "context define exited $LASTEXITCODE"
$null = & $Exe context home
$written = [IO.File]::ReadAllText($env:TASKRC, $utf8)
$expected = "# $korean`r`nurgency.age.max=10`r`ncontext.home.read=project:$korean`r`ncontext.home.write=project:$korean`r`ncontext=home`r`n"
Assert ($written -ceq $expected) "the taskrc is: $written"
$listed = (& $Exe rc.verbose=nothing rc.report.next.columns=description rc.report.next.labels=D next) -join '|'
Assert ($listed -ceq $korean) "next in a Context lists: $listed"
$env:TASKRC = "$Out/taskrc"

Write-Host "PowerShell $($PSVersionTable.PSVersion)"
if ($failures.Count) { throw "$($failures.Count) failures" }
Write-Host 'passed'
exit 0
