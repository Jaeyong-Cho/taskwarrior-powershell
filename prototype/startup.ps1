# How long a new process takes to start, and to start and read a database through a library compiled ahead.
param([string]$Db)
$ErrorActionPreference = 'Stop'
$shell = (Get-Process -Id $PID).Path
$source = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot/storage.ps1"), "(?s)@'\r?\n(.*?)\r?\n'@").Groups[1].Value -replace 'LIBNAME', 'winsqlite3'
$dll = Join-Path ([IO.Path]::GetTempPath()) "sq-$PID.dll"
Add-Type -TypeDefinition $source -OutputAssembly $dll
$read = "[void][Reflection.Assembly]::LoadFrom('$dll'); [Sq]::Open('$Db'); [Sq]::Run('select data from tasks').Count"
$runs = [ordered]@{
    'start only'                    = '1'
    'start, compile'                = "Add-Type -TypeDefinition ([IO.File]::ReadAllText('$dll.cs')); 1"
    'start, load compiled and read' = $read
}
[IO.File]::WriteAllText("$dll.cs", $source)
foreach ($name in $runs.Keys) {
    $times = foreach ($i in 1..11) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        $said = & $shell -NoProfile -NonInteractive -Command $runs[$name]
        if ($LASTEXITCODE -or -not $said) { throw "$name failed: $said" }
        $watch.ElapsedMilliseconds
    }
    # The first run warms the disk cache.
    $sorted = $times | Select-Object -Skip 1 | Sort-Object
    '{0,-30} median {1} ms, {2} to {3} ms, printed {4}' -f $name, $sorted[5], $sorted[0], $sorted[-1], $said
}
