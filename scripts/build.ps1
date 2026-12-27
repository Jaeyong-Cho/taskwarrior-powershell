# Compiles src/TaskwarriorPowerShell.dll with Windows PowerShell 5.1. A library of .NET Framework loads
# in PowerShell 7 too, but not the other way round.
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSEdition -ne 'Desktop') { throw 'Run this with Windows PowerShell 5.1 (powershell.exe).' }
$src = Join-Path (Split-Path $PSScriptRoot) 'src'
Add-Type -TypeDefinition ([IO.File]::ReadAllText("$src/Sqlite.cs")) -OutputAssembly "$src/TaskwarriorPowerShell.dll"
