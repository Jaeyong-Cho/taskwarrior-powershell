# How long `task export` takes in a new process, started from this shell.
#   tests/startup.ps1 -Exe <task.exe> -Out <empty directory>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
[void][IO.Directory]::CreateDirectory($Out)
$env:TASKRC = "$Out/taskrc"
[IO.File]::WriteAllText($env:TASKRC, '')

function Measure-Task([string]$Name, [string[]]$Arguments, [int]$Code = 0) {
    $times = foreach ($i in 1..11) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $said = & $Exe @Arguments 2>$null
        $time = $watch.Elapsed.TotalMilliseconds
        if ($LASTEXITCODE -ne $Code) { throw "$Name exited $LASTEXITCODE" }
        $time
    }
    # The first run warms the disk cache.
    $sorted = @($times | Select-Object -Skip 1 | Sort-Object)
    '{0,-34} median {1:n1} ms, {2:n1} to {3:n1} ms, printed {4} lines' -f $Name,
    (($sorted[4] + $sorted[5]) / 2), $sorted[0], $sorted[-1], @($said).Count
}

# A refused command does no more than start and read its settings.
$ErrorActionPreference = 'Continue' # 2>$null of a failing program stops Windows PowerShell otherwise
Measure-Task 'start only (a refused command)' @('none') 2
$count = 0
foreach ($tasks in 1, 2000) {
    $env:TASKDATA = "$Out/tasks-$tasks"
    foreach ($i in 1..$tasks) {
        $null = & $Exe rc.verbose=nothing add "Task number $i" project:measured +tag
        if ($LASTEXITCODE) { throw "add exited $LASTEXITCODE" }
    }
    Measure-Task "export of $tasks" @('export')
    Measure-Task "export of $tasks with rc.gc=0" @('rc.gc=0', 'export')
    Measure-Task "filtered $tasks with rc.gc=0" @('rc.gc=0', '(project:measured +tag -BLOCKED)', 'export')
    Measure-Task "searched $tasks with rc.gc=0" @('rc.gc=0', 'rc.regex=0', 'rc.search.case.sensitive=0', 'description.contains:number 1', 'export')
    Measure-Task "filtered $tasks" @('+tag', 'export')
}
Measure-Task 'add to 2000' @('add', 'one more')
exit 0
