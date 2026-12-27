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
# What taskfactory runs at each refresh, one after the other: src/refresh.rs there.
$env:TASKDATA = "$Out/tasks-2000"
$null = & $Exe rc.confirmation=off rc.bulk=0 rc.verbose=nothing 1-500 done
$null = & $Exe export # renumbers the IDs
$null = & $Exe rc.confirmation=off rc.bulk=0 rc.verbose=nothing 1-100 modify depends:200
$read = 'rc.gc=0', 'rc.recurrence=0', 'rc.hooks=0'
$summary = $read + @('rc.verbose=nothing', 'rc.context=', 'rc.color=off', 'rc.detection=off', 'rc.defaultwidth=0',
    'rc.print.empty.columns=1', 'rc.column.padding=1', 'rc.row.padding=0', 'rc.indent.report=0',
    'rc.report.next.columns=uuid,status,entry.epoch,start.epoch,end.epoch,tags.count,tags,project',
    'rc.report.next.labels=UUID                                ,STATUS   ,ENTRY     ,START     ,END       ,COUNT,TAGS,PROJECT')
$times = foreach ($i in 1..11) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $null = & $Exe @read _show
    $listed = @(& $Exe @summary limit:0 next)
    $finished = @(& $Exe @summary rc.report.next.filter=status:completed limit:0 next)
    $blocking = @(& $Exe @read +BLOCKING _uuids)
    $page = @($listed | Select-Object -First 50 | ForEach-Object { $_.Substring(0, 36) })
    $exported = @(& $Exe @read @page export)
    $time = $watch.Elapsed.TotalMilliseconds
    if ($LASTEXITCODE) { throw "a refresh exited $LASTEXITCODE" }
    $time
}
if ($listed.Count -ne 1500 -or $finished.Count -ne 500 -or $blocking.Count -ne 1 -or $exported.Count -ne 52) {
    throw "a refresh listed $($listed.Count), $($finished.Count), $($blocking.Count), $($exported.Count)"
}
$sorted = @($times | Select-Object -Skip 1 | Sort-Object)
'{0,-34} median {1:n1} ms, {2:n1} to {3:n1} ms' -f 'taskfactory refresh of 2000',
(($sorted[4] + $sorted[5]) / 2), $sorted[0], $sorted[-1]

Measure-Task 'add to 2000' @('add', 'one more')
exit 0
