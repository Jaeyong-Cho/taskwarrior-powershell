# How long `task export` takes in a new process, over the time a new process takes.
param([string]$Data)
$ErrorActionPreference = 'Stop'
$shell = (Get-Process -Id $PID).Path
$env:TASKDATA = $Data
$runs = [ordered]@{
    'start only'       = @('-Command', '1')
    'start and export' = @('-File', (Join-Path (Split-Path $PSScriptRoot) 'src/task.ps1'), 'export')
}
foreach ($name in $runs.Keys) {
    $arguments = $runs[$name]
    $times = foreach ($i in 1..11) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $said = & $shell -NoProfile -NonInteractive @arguments
        if ($LASTEXITCODE -or -not $said) { throw "$name failed: $said" }
        $watch.ElapsedMilliseconds
    }
    # The first run warms the disk cache.
    $sorted = $times | Select-Object -Skip 1 | Sort-Object
    '{0,-18} median {1} ms, {2} to {3} ms, printed {4} lines' -f $name, $sorted[5], $sorted[0], $sorted[-1], @($said).Count
}
