# The commands. See Parse.ps1 for the command line and Store.ps1 for the database.
$ErrorActionPreference = 'Stop'

$IsWindowsSystem = $env:OS -eq 'Windows_NT'
if (-not ('TaskwarriorPowerShell.Sqlite' -as [type])) {
    # A release carries the library compiled, since compiling at each start is slow. A checkout need not.
    $library = Join-Path $PSScriptRoot 'TaskwarriorPowerShell.dll'
    if ($IsWindowsSystem -and (Test-Path -LiteralPath $library)) { Add-Type -LiteralPath $library }
    else {
        $source = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'Sqlite.cs'))
        if (-not $IsWindowsSystem) { $source = $source.Replace('"winsqlite3"', '"libsqlite3.so.0"') }
        Add-Type -TypeDefinition $source
    }
}

. (Join-Path $PSScriptRoot 'Store.ps1')
. (Join-Path $PSScriptRoot 'Parse.ps1')

function Expand-HomePath([string]$Path) {
    $userHome = if ($IsWindowsSystem) { $env:USERPROFILE } else { $env:HOME }
    if ($Path -cmatch '^~(?=$|[\\/])') { $Path = $userHome + $Path.Substring(1) }
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
}

# The settings of the taskrc and of the command line.
function Read-Config($Overrides) {
    $config = New-Object 'System.Collections.Generic.Dictionary[string,string]'
    $path = if ($Overrides.ContainsKey('rc')) { $Overrides['rc'] } elseif ($env:TASKRC) { $env:TASKRC } else { '~/.taskrc' }
    $path = Expand-HomePath $path
    if ([IO.File]::Exists($path)) {
        foreach ($line in [IO.File]::ReadAllLines($path)) {
            $name, $value = $line.Split('#')[0].Split('=', 2)
            if ($null -ne $value) { $config[$name.Trim()] = $value.Trim() }
        }
    }
    if ($env:TASKDATA) { $config['data.location'] = $env:TASKDATA }
    foreach ($name in $Overrides.Keys) { $config[$name] = $Overrides[$name] }
    if (-not $config['data.location']) { $config['data.location'] = '~/.task' }
    $config
}

# Messages that rc.verbose turns off.
function Write-Feedback($Context, [string]$Text) {
    if ($Context.Verbose -ccontains 'affected') { $Text }
}

function Write-Problem([string]$Text) {
    [Console]::Error.WriteLine($Text)
}

# Returns yes, no, all or quit. Nobody can answer when input is redirected, so that is no.
function Read-Confirmation($Context, [string]$Question, [string[]]$Answers = @('yes', 'no')) {
    if ($Context.Config.ContainsKey('confirmation') -and '1', 'y', 'yes', 'on', 'true' -notcontains $Context.Config['confirmation']) {
        return 'yes'
    }
    if ([Console]::IsInputRedirected) {
        Write-Problem "$Question Input is redirected, so nothing was changed. Pass rc.confirmation=off to go ahead."
        return 'quit'
    }
    while ($true) {
        [Console]::Out.Write("$Question ($($Answers -join '/')) ")
        $typed = [Console]::ReadLine()
        if ($null -eq $typed) { return 'no' }
        $typed = $typed.Trim()
        foreach ($answer in $Answers) {
            if ($typed -and $answer.StartsWith($typed, [StringComparison]::OrdinalIgnoreCase)) { return $answer }
        }
    }
}

# The uuids of the targets, those with an ID first.
function Resolve-Target($Db, [string[]]$Targets) {
    $set = Get-WorkingSet $Db
    $found = New-Object 'System.Collections.Generic.HashSet[string]'
    foreach ($target in $Targets) {
        if ($target -cmatch $IdPattern) {
            if ($set.ContainsKey([int]$target)) { [void]$found.Add($set[[int]$target]) }
        }
        else {
            foreach ($row in $Db.Query('select uuid from tasks where substr(uuid, 1, length(?1)) = ?1', $target)) {
                [void]$found.Add($row[0])
            }
        }
    }
    $ordered = @($set.Values | Where-Object { $found.Remove($_) }) + @($found | Sort-Object)
    , [string[]]$ordered
}

function Get-TaskLabel($Db, [string]$Uuid) {
    $row = $Db.Query('select id from working_set where uuid = ?', $Uuid)
    if ($row.Count) { $row[0][0] } else { $Uuid.Substring(0, 8) }
}

function Test-Open($Map) {
    'completed', 'deleted' -cnotcontains $Map['status']
}

function Get-DependencyUuid($Map) {
    foreach ($key in $Map.Keys) { if ($key.StartsWith('dep_', [StringComparison]::Ordinal)) { $key.Substring(4) } }
}

# `tags` and `depends` repeat the tag_ and dep_ properties, for older readers of the database.
function Set-JoinedProperty($Map, [string]$Name, [string]$Prefix) {
    $values = @(foreach ($key in $Map.Keys) {
            if ($key.StartsWith($Prefix, [StringComparison]::Ordinal)) { $key.Substring($Prefix.Length) }
        })
    if ($values) { $Map[$Name] = $values -join ',' } else { [void]$Map.Remove($Name) }
}

# Whether the dependencies of $Map lead back to $Uuid.
function Test-Circular($Db, [string]$Uuid, $Map) {
    $seen = New-Object 'System.Collections.Generic.HashSet[string]'
    $next = New-Object 'System.Collections.Generic.Stack[string]'
    foreach ($dependency in Get-DependencyUuid $Map) { $next.Push($dependency) }
    while ($next.Count) {
        $current = $next.Pop()
        if ($current -ceq $Uuid) { return $true }
        if (-not $seen.Add($current)) { continue }
        $other = Get-TaskMap $Db $current
        if ($null -eq $other -or -not (Test-Open $other)) { continue }
        foreach ($dependency in Get-DependencyUuid $other) { $next.Push($dependency) }
    }
    $false
}

function Set-Dependency($Db, [string]$Uuid, $Map, [string]$Value) {
    if ($Value -ceq '') {
        foreach ($dependency in @(Get-DependencyUuid $Map)) { [void]$Map.Remove("dep_$dependency") }
    }
    foreach ($item in $Value.Split(',')) {
        if (-not $item) { continue }
        $remove = $item.StartsWith('-')
        $written = if ($remove) { $item.Substring(1) } else { $item }
        $other = if ($written -match $UuidPattern -and $written.Length -eq 36) { $written.ToLowerInvariant() }
        elseif ($written -cmatch $IdPattern -or $written -match $UuidPattern) {
            $found = Resolve-Target $Db $written.ToLowerInvariant()
            if ($found) { $found[0] }
        }
        if ($remove) {
            if (-not $other -or -not $Map.Remove("dep_$other")) { throw "Could not delete a dependency on task $written - not found." }
            continue
        }
        if (-not $other) { throw "Could not create a dependency on task $written - not found." }
        if ($other -ceq $Uuid) { throw 'A task cannot be dependent on itself.' }
        if ($Map.ContainsKey("dep_$other")) {
            Write-Problem "Task $(Get-TaskLabel $Db $Uuid) already depends on task $written."
            continue
        }
        $Map["dep_$other"] = 'x'
        if (Test-Circular $Db $Uuid $Map) { throw 'Circular dependency detected and disallowed.' }
    }
    Set-JoinedProperty $Map 'depends' 'dep_'
}

function Set-Modification($Db, [string]$Uuid, $Map, $Modification) {
    foreach ($change in $Modification.Changes) {
        if ($change.ContainsKey('Tag')) {
            $key = "tag_$($change.Tag)"
            if ($change.Add -eq $Map.ContainsKey($key)) { continue }
            if ($change.Add) { $Map[$key] = 'x' } else { [void]$Map.Remove($key) }
            Set-JoinedProperty $Map 'tags' 'tag_'
        }
        elseif ($change.Name -ceq 'depends') { Set-Dependency $Db $Uuid $Map $change.Value }
        elseif ($change.Value -ceq '') { [void]$Map.Remove($change.Name) }
        else { $Map[$change.Name] = $change.Value }
    }
}

function Add-Annotation($Map, [string]$Text, [long]$Time) {
    while ($Map.ContainsKey("annotation_$Time")) { $Time++ }
    $Map["annotation_$Time"] = $Text
}

# Fills in what follows from the status, then stores the Task if anything changed.
function Save-Modified($Context, $Transaction, [string]$Uuid, $Old, $New) {
    if ($New['status'] -ceq 'pending') { [void]$New.Remove('end') }
    elseif (-not (Test-Open $New) -and -not $New.ContainsKey('end')) { $New['end'] = $Context.Time }
    $same = $Old -and $Old.Count -eq $New.Count
    if ($same) {
        foreach ($key in $New.Keys) { if (-not $Old.ContainsKey($key) -or $Old[$key] -cne $New[$key]) { $same = $false; break } }
    }
    if ($same) { return $false }
    $New['modified'] = $Context.Time
    Save-Task $Transaction $Uuid $Old $New
    $true
}

function Invoke-Add($Context) {
    $modification = Read-Modification $Context.Line.Words 'add' $Context.Config $Context.Now
    if (-not $modification.Text) { throw 'Additional text must be provided.' }
    if ($Context.Line.Targets) { throw 'add takes no ID or UUID before it.' }
    $uuid = [guid]::NewGuid().ToString()
    $map = New-TaskMap
    $map['description'] = $modification.Text
    $map['entry'] = $Context.Time
    $map['status'] = 'pending'
    $db = $Context.Db
    Invoke-Transaction $db {
        Set-Modification $db $uuid $map $modification
        [void](Save-Modified $Context @{ Db = $db; UndoPoint = $false } $uuid $null $map)
    }
    if ($Context.Verbose -ccontains 'new-uuid') { "Created task $uuid." }
    elseif ($Context.Verbose -ccontains 'new-id') { "Created task $(Get-TaskLabel $db $uuid)." }
}

# What each command does to one Task. It returns why it cannot, or nothing.
$Edits = @{
    modify   = {
        param($Context, $Map, $Modification, $Label)
        if ($Modification.Text) { $Map['description'] = $Modification.Text }
    }
    start    = {
        param($Context, $Map, $Modification, $Label)
        if ($Map.ContainsKey('start')) { return "Task $Label '$($Map['description'])' already started." }
        $Map['start'] = $Context.Time
        if (-not (Test-Open $Map)) { $Map['status'] = 'pending' }
    }
    stop     = {
        param($Context, $Map, $Modification, $Label)
        if (-not $Map.Remove('start')) { return "Task $Label '$($Map['description'])' not started." }
    }
    done     = {
        param($Context, $Map, $Modification, $Label)
        if (-not (Test-Open $Map)) { return "Task $Label '$($Map['description'])' is neither pending nor waiting." }
        $Map['status'] = 'completed'
        [void]$Map.Remove('start')
    }
    delete   = {
        param($Context, $Map, $Modification, $Label)
        if ($Map['status'] -ceq 'deleted') { return "Task $Label '$($Map['description'])' is not deletable." }
        $Map['status'] = 'deleted'
    }
    annotate = { }
    denotate = {
        param($Context, $Map, $Modification, $Label)
        $keys = @($Map.Keys | Where-Object { $_.StartsWith('annotation_', [StringComparison]::Ordinal) })
        if (-not $keys) { throw 'The specified task has no annotations that can be deleted.' }
        $pattern = $Context.Line.Words -join ' '
        $key = @($keys | Where-Object { $Map[$_] -ceq $pattern }) + @($keys | Where-Object { $Map[$_].Contains($pattern) }) |
            Select-Object -First 1
        if (-not $key) { return "Did not find any matching annotation to be deleted for '$pattern'." }
        $Context.Removed = $Map[$key]
        [void]$Map.Remove($key)
    }
}

# The words of the official program: before each Task, and in the total.
$Verbs = @{
    modify   = 'Modifying', 'Modified'
    start    = 'Starting', 'Started'
    stop     = 'Stopping', 'Stopped'
    done     = 'Completed', 'Completed'
    delete   = 'Deleting', 'Deleted'
    annotate = 'Annotating', 'Annotated'
    denotate = $null, 'Denotated'
}

function Invoke-Edit($Context) {
    $command = $Context.Line.Command
    $db = $Context.Db
    if (-not $Context.Line.Targets) { throw "Say which tasks to $command, by ID or UUID." }
    $words = if ($command -ceq 'denotate') { @() } else { $Context.Line.Words }
    $modification = Read-Modification $words $command $Context.Config $Context.Now
    if ($command -ceq 'annotate' -and -not $modification.Text -and -not $modification.Changes.Count) {
        throw 'Additional text must be provided.'
    }
    $uuids = Resolve-Target $db $Context.Line.Targets
    if (-not $uuids) {
        Write-Problem 'No tasks specified.'
        $Context.ExitCode = 1
        return
    }
    if ($uuids.Count -gt 1) { Write-Feedback $Context "This command will alter $($uuids.Count) tasks." }

    # Ask before taking the lock, so that another program is not kept waiting for the answer.
    if ($command -ceq 'delete') {
        $answers = if ($uuids.Count -gt 1) { 'yes', 'no', 'all', 'quit' } else { 'yes', 'no' }
        $all = $false
        $confirmed = New-Object 'System.Collections.Generic.List[string]'
        foreach ($uuid in $uuids) {
            $map = Get-TaskMap $db $uuid
            if (-not $all -and $map['status'] -cne 'deleted') {
                $answer = Read-Confirmation $Context "Delete task $(Get-TaskLabel $db $uuid) '$($map['description'])'?" $answers
                $all = $answer -ceq 'all'
                if ($answer -cne 'yes' -and -not $all) {
                    Write-Feedback $Context 'Task not deleted.'
                    $Context.ExitCode = 1
                    if ($answer -ceq 'quit') { break }
                    continue
                }
            }
            $confirmed.Add($uuid)
        }
        $uuids = $confirmed
    }

    $messages = New-Object 'System.Collections.Generic.List[string]'
    $done = @{ Changed = 0 }
    Invoke-Transaction $db {
        $transaction = @{ Db = $db; UndoPoint = $false }
        foreach ($uuid in $uuids) {
            $old = Get-TaskMap $db $uuid
            if ($null -eq $old) { continue }
            $new = New-TaskMap $old
            $label = Get-TaskLabel $db $uuid
            $problem = & $Edits[$command] $Context $new $modification $label
            if ($problem) {
                $messages.Add($problem)
                $Context.ExitCode = 1
                continue
            }
            Set-Modification $db $uuid $new $modification
            if ($modification.Text -and $command -cne 'modify') { Add-Annotation $new $modification.Text ([long]$Context.Time) }
            if (-not (Save-Modified $Context $transaction $uuid $old $new)) { continue }
            $done.Changed++
            if ($command -ceq 'denotate') { $messages.Add("Found annotation '$($Context.Removed)' and deleted it.") }
            elseif ($Context.Verbose -ccontains 'affected') { $messages.Add("$($Verbs[$command][0]) task $label '$($new['description'])'.") }
        }
    }
    $messages
    Write-Feedback $Context "$($Verbs[$command][1]) $($done.Changed) $(if ($done.Changed -eq 1) { 'task' } else { 'tasks' })."
}

function Invoke-Undo($Context) {
    if ($Context.Line.Targets -or $Context.Line.Words) { throw 'undo takes no arguments.' }
    $db = $Context.Db
    $operations = @(Get-UndoOperations $db)
    $changes = @($operations | Where-Object { $_.Kind })
    if (-not $changes) { 'No operations to undo.' }
    else {
        "The following $($changes.Count) operations would be reverted:"
        for ($i = $changes.Count - 1; $i -ge 0; $i--) {
            $change = $changes[$i]
            $what = if ($change.Kind -ceq 'Create') { 'Create task' }
            elseif ($change.Kind -ceq 'Delete') { 'Delete (purge) task' }
            elseif ($null -eq $change.Old) { "Add property '$($change.Property)' with value '$($change.New)'" }
            elseif ($null -eq $change.New) { "Delete property '$($change.Property)' (was '$($change.Old)')" }
            else { "Update property '$($change.Property)' from '$($change.Old)' to '$($change.New)'" }
            "$($change.Uuid) $what"
        }
        $question = 'The undo command is not reversible.  Are you sure you want to revert to the previous state?'
        if ((Read-Confirmation $Context $question) -cne 'yes') {
            $Context.ExitCode = 1
            return
        }
    }
    Invoke-Transaction $db {
        if ((@(Get-UndoOperations $db).Id -join ',') -cne ($operations.Id -join ',')) {
            throw 'Could not undo: other operations have occurred.'
        }
        Undo-Operations $db $operations
    }
}

function ConvertTo-IsoDate([string]$Epoch) {
    $seconds = 0L
    if (-not [long]::TryParse($Epoch, [ref]$seconds)) { return $Epoch }
    [DateTimeOffset]::FromUnixTimeSeconds($seconds).ToString("yyyyMMdd'T'HHmmss'Z'", [Globalization.CultureInfo]::InvariantCulture)
}

function ConvertTo-ExportLine([string]$Uuid, $Map, [int]$Id) {
    $map = New-TaskMap $Map
    $map['uuid'] = $Uuid
    $fields = New-Object 'System.Collections.Generic.List[string]'
    $fields.Add("`"id`":$Id")
    $annotations = @()
    $tags = @()
    $depends = @()
    foreach ($key in $map.Keys) {
        $value = $map[$key]
        if ($key.StartsWith('annotation_', [StringComparison]::Ordinal)) {
            $annotations += '{{"entry":"{0}","description":{1}}}' -f (ConvertTo-IsoDate $key.Substring(11)), (ConvertTo-JsonString $value)
        }
        elseif ($key.StartsWith('tag_', [StringComparison]::Ordinal)) { $tags += ConvertTo-JsonString $key.Substring(4) }
        elseif ($key.StartsWith('dep_', [StringComparison]::Ordinal)) { $depends += ConvertTo-JsonString $key.Substring(4) }
        elseif ($key -ceq 'tags' -or $key -ceq 'depends' -or $value -ceq '') { continue }
        else {
            if ($DateAttributes + 'end', 'entry', 'modified', 'start' -ccontains $key) { $value = ConvertTo-IsoDate $value }
            $json = if ($key -ceq 'imask' -and $value -cmatch '^\d+$') { $value } else { ConvertTo-JsonString $value }
            $fields.Add("$(ConvertTo-JsonString $key):$json")
        }
    }
    if ($annotations) { $fields.Add("`"annotations`":[$($annotations -join ',')]") }
    if ($tags) { $fields.Add("`"tags`":[$($tags -join ',')]") }
    if ($depends) { $fields.Add("`"depends`":[$($depends -join ',')]") }
    "{$($fields -join ',')}"
}

function Invoke-Export($Context) {
    if ($Context.Line.Words) { throw 'export takes no arguments after it.' }
    $db = $Context.Db
    Invoke-Transaction $db {
        # As the official program does before it shows Tasks: close the gaps in the IDs, then
        # delete the Tasks whose `until` has passed.
        Update-WorkingSet $db -Renumber
        $transaction = @{ Db = $db; UndoPoint = $false }
        $sql = "select t.uuid from working_set w join tasks t on t.uuid = w.uuid
            where json_extract(t.data, '$.status') = 'pending' and cast(json_extract(t.data, '$.until') as integer) between 1 and ?"
        foreach ($row in $db.Query($sql, "$([long]$Context.Time - 1)")) {
            $old = Get-TaskMap $db $row[0]
            $new = New-TaskMap $old
            $new['status'] = 'deleted'
            [void](Save-Modified $Context $transaction $row[0] $old $new)
        }
    }
    $ids = @{}
    $set = Get-WorkingSet $db
    foreach ($id in $set.Keys) { $ids[$set[$id]] = $id }
    $maps = Get-TaskMaps $db
    $uuids = if ($Context.Line.Targets) { Resolve-Target $db $Context.Line.Targets } else { $maps.Keys }
    $sorted = @($uuids | Sort-Object { [int]$ids[$_] }, { $_ })
    '['
    for ($i = 0; $i -lt $sorted.Count; $i++) {
        $line = ConvertTo-ExportLine $sorted[$i] $maps[$sorted[$i]] ([int]$ids[$sorted[$i]])
        if ($i -lt $sorted.Count - 1) { "$line," } else { $line }
    }
    ']'
}

# Runs one command line and sets $LASTEXITCODE: 0, or 1 when a Task was left as it was, or 2 on an error.
function Invoke-Task([string[]]$Arguments) {
    $context = @{ ExitCode = 0; Db = $null }
    try {
        $context.Line = Split-CommandLine $Arguments
        $context.Config = Read-Config $context.Line.Overrides
        $context.Now = [DateTime]::Now
        $context.Time = "$(ConvertTo-UnixTime $context.Now)"
        $verbose = "$($context.Config['verbose'])"
        $context.Verbose = if ('', '1', 'on', 'yes', 'y', 'true' -contains $verbose) { 'affected', 'new-id' } else { $verbose.Split(',') }
        $context.Db = Open-Database (Expand-HomePath $context.Config['data.location'])
        switch -CaseSensitive ($context.Line.Command) {
            'add' { Invoke-Add $context }
            'undo' { Invoke-Undo $context }
            'export' { Invoke-Export $context }
            default { Invoke-Edit $context }
        }
    }
    catch {
        Write-Problem $_.Exception.GetBaseException().Message
        $context.ExitCode = 2
    }
    finally {
        if ($context.Db) { $context.Db.Dispose() }
    }
    $global:LASTEXITCODE = $context.ExitCode
}

function task {
    Invoke-Task (Get-TaskArgument $MyInvocation $args)
}

Export-ModuleMember -Function task
