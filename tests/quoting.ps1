# Prints what reaches a program for arguments typed in this shell, to document what PowerShell
# changes before task.exe sees it. It asserts nothing.
#   tests/quoting.ps1 -Exe <task.exe> -Data <empty directory>
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Data)
$ErrorActionPreference = 'Continue'
$env:TASKDATA = $Data
$env:TASKRC = "$Data.taskrc"
$echo = 'import sys, json; print(json.dumps(sys.argv[1:]))'
[IO.File]::WriteAllText("$Data.echo.py", $echo)
function Show([string]$Line) {
    $said = Invoke-Expression "python `"$Data.echo.py`" $Line"
    '{0,-32} {1}' -f $Line, $said
}
"PowerShell $($PSVersionTable.PSVersion) $PSNativeCommandArgumentPassing"
Show '''say "hi"'''
Show '''say \"hi\"'''
Show '''"quoted"'''
Show '''\"quoted\"'''
Show 'project:"two words"'
Show '"" after'
Show '''a b\'''
Show '''a b\\'''
Show '-- -x:y -x.y:z --'
Show '''-x:y'' ''-x.y:z'''
Show '1,2 depends:1,2 +tag -tag'
Show 'depends:-1,2'
Show '007 1kb 0x10'
Show '@home'
Show '''@home'' ''a;b'''
Show '(1) a`,b $null after'
Show '''(project:home or +errand)'' export'
Show '(+a) export'
Show '!(+a) export'
Show '''!(+a)'' export'
Show 'project:"my project" rc.regex=0 project.is:home'
Show '''description.contains:say "hi"'''
Show '''description.contains:say \"hi\"'''
Show '--% %OS% "x y"'
'--- the same through task.exe'
$null = & $Exe add -- 'say "hi"' end
(& $Exe export) -join ''
'--- Korean that the shell captures, by the encoding it reads with'
$korean = -join [char[]](0xD55C, 0xAE00)
$env:TASKDATA = "$Data-korean"
$null = & $Exe add $korean
foreach ($encoding in [Text.Encoding]::GetEncoding(949), (New-Object Text.UTF8Encoding $false)) {
    [Console]::OutputEncoding = $encoding
    $said = ((& $Exe export) -join '' | ConvertFrom-Json).description
    '{0}: captured as sent: {1}' -f $encoding.WebName, ($said -ceq $korean)
}
exit 0
