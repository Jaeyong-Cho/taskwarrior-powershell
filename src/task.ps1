# `task` for a program that starts a process: powershell -NoProfile -File src/task.ps1 <arguments>
$ErrorActionPreference = 'Stop'
$encoding = [Console]::OutputEncoding
try {
    # A redirected stream is read by a program, which expects UTF-8.
    if ([Console]::IsOutputRedirected -or [Console]::IsErrorRedirected) {
        [Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
    }
    $module = Import-Module (Join-Path $PSScriptRoot 'TaskwarriorPowerShell.psd1') -PassThru
    & $module { param($invocation, $arguments) Invoke-Task (Get-TaskArgument $invocation $arguments) } $MyInvocation $args
}
finally {
    [Console]::OutputEncoding = $encoding
}
exit $LASTEXITCODE
