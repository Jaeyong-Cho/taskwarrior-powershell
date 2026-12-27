# The database of TaskChampion. A Task is a map of strings, as it is stored.

# TaskChampion's schema 0.1, which the official task 3.4.2 creates. The text is kept in the database,
# so it is kept as TaskChampion writes it.
$Schema = @(
    'CREATE TABLE IF NOT EXISTS operations (id INTEGER PRIMARY KEY AUTOINCREMENT, data STRING);'
    'CREATE TABLE IF NOT EXISTS sync_meta (key STRING PRIMARY KEY, value STRING);'
    'CREATE TABLE IF NOT EXISTS tasks (uuid STRING PRIMARY KEY, data STRING);'
    'CREATE TABLE IF NOT EXISTS working_set (id INTEGER PRIMARY KEY, uuid STRING);'
    @'
ALTER TABLE operations ADD COLUMN uuid GENERATED ALWAYS AS (
                coalesce(json_extract(data, "$.Update.uuid"),
                         json_extract(data, "$.Create.uuid"),
                         json_extract(data, "$.Delete.uuid"))) VIRTUAL
'@.Replace("`r", '')
    'CREATE INDEX operations_by_uuid ON operations (uuid)'
    'ALTER TABLE operations ADD COLUMN synced bool DEFAULT false'
    'CREATE INDEX operations_by_synced ON operations (synced)'
    @'
CREATE TABLE IF NOT EXISTS version (
                singleton INTEGER PRIMARY KEY CHECK (singleton = 0),
                major INTEGER,
                minor INTEGER)
'@.Replace("`r", '')
    'INSERT INTO version (singleton, major, minor) VALUES (0, 0, 1)'
)

# Statuses whose Tasks have an ID.
$InWorkingSet = 'pending', 'recurring', 'iterative'

function New-TaskMap($From) {
    $map = New-Object 'System.Collections.Generic.SortedDictionary[string,string]' ([StringComparer]::Ordinal)
    if ($From) { foreach ($key in $From.Keys) { $map[$key] = $From[$key] } }
    $map
}

function Open-Database([string]$Directory) {
    [void][IO.Directory]::CreateDirectory($Directory)
    $db = New-Object TaskwarriorPowerShell.Sqlite (Join-Path $Directory 'taskchampion.sqlite3')
    try {
        $tables = @($db.Query("select name from sqlite_master where type = 'table'") | ForEach-Object { $_[0] })
        if ($tables -cnotcontains 'tasks') {
            [void]$db.Query('pragma journal_mode = wal')
            Invoke-Transaction $db {
                # Another process may have created it while this one waited for the lock.
                if (-not $db.Query("select 1 from sqlite_master where name = 'tasks'").Count) {
                    foreach ($statement in $Schema) { [void]$db.Query($statement) }
                }
            }
        }
        elseif ($tables -cnotcontains 'version') {
            throw "The database in $Directory is older than Taskwarrior 3. Open it once with the official task."
        }
        $version = $db.Query('select major, minor from version')
        if ($version.Count -and ([int]$version[0][0] -gt 0 -or [int]$version[0][1] -gt 2)) {
            throw "Database is too new for this version of TaskwarriorPowerShell ($($version[0] -join '.'))."
        }
    }
    catch {
        $db.Dispose()
        throw
    }
    $db
}

function Invoke-Transaction($Db, [scriptblock]$Body) {
    [void]$Db.Query('begin immediate')
    # $Body sees the variables of this function before those of its caller, so the name is unlikely.
    $transactionCommitted = $false
    try {
        & $Body
        [void]$Db.Query('commit')
        $transactionCommitted = $true
    }
    finally {
        if (-not $transactionCommitted) { [void]$Db.Query('rollback') }
    }
}

function ConvertTo-JsonString($Value) {
    if ($null -eq $Value) { 'null' } else { [TaskwarriorPowerShell.Sqlite]::Quote($Value) }
}

# All Tasks by uuid, or the one that has the given uuid.
function Get-TaskMaps($Db, $Uuid) {
    $sql = 'select t.uuid, j.key, j.value from tasks t left join json_each(t.data) j'
    $rows = if ($Uuid) { $Db.Query("$sql where t.uuid = ?", $Uuid) } else { $Db.Query($sql) }
    $maps = New-Object 'System.Collections.Generic.Dictionary[string,object]'
    foreach ($row in $rows) {
        if (-not $maps.ContainsKey($row[0])) { $maps[$row[0]] = New-TaskMap }
        if ($null -ne $row[1]) { $maps[$row[0]][$row[1]] = $row[2] }
    }
    $maps
}

function Get-TaskMap($Db, [string]$Uuid) {
    $maps = Get-TaskMaps $Db $Uuid
    if ($maps.ContainsKey($Uuid)) { $maps[$Uuid] }
}

function Save-Row($Db, [string]$Uuid, $Map) {
    $fields = foreach ($key in $Map.Keys) { (ConvertTo-JsonString $key) + ':' + (ConvertTo-JsonString $Map[$key]) }
    [void]$Db.Query('insert or replace into tasks (uuid, data) values (?, ?)', $Uuid, "{$($fields -join ',')}")
}

function Add-Operation($Db, [string]$Json) {
    [void]$Db.Query('insert into operations (data) values (?)', $Json)
}

# The only way a command changes a Task. $Old is null for a new one. $Transaction is one command's
# @{ Db; UndoPoint }, inside Invoke-Transaction, so that one undo takes back the whole command.
function Save-Task($Transaction, [string]$Uuid, $Old, $New) {
    $db = $Transaction.Db
    $keys = New-Object 'System.Collections.Generic.SortedSet[string]' ([StringComparer]::Ordinal)
    foreach ($map in $Old, $New) { if ($map) { foreach ($key in $map.Keys) { [void]$keys.Add($key) } } }
    $timestamp = [DateTime]::UtcNow.ToString("yyyy-MM-ddTHH:mm:ss.fffffff'Z'", [Globalization.CultureInfo]::InvariantCulture)
    $operations = @(
        foreach ($key in $keys) {
            $before = if ($Old -and $Old.ContainsKey($key)) { $Old[$key] }
            $after = if ($New.ContainsKey($key)) { $New[$key] }
            if ($null -ne $before -and $null -ne $after -and $before -ceq $after) { continue }
            '{{"Update":{{"uuid":"{0}","property":{1},"old_value":{2},"value":{3},"timestamp":"{4}"}}}}' -f
                $Uuid, (ConvertTo-JsonString $key), (ConvertTo-JsonString $before), (ConvertTo-JsonString $after), $timestamp
        }
    )
    if (-not $operations) { return }
    if (-not $Transaction.UndoPoint) {
        Add-Operation $db '"UndoPoint"'
        $Transaction.UndoPoint = $true
    }
    if (-not $Old) { Add-Operation $db "{`"Create`":{`"uuid`":`"$Uuid`"}}" }
    foreach ($operation in $operations) { Add-Operation $db $operation }
    Save-Row $db $Uuid $New
    if ($InWorkingSet -ccontains $New['status'] -and -not ($Old -and $InWorkingSet -ccontains $Old['status'])) {
        Add-WorkingSet $db $Uuid
    }
}

function Add-WorkingSet($Db, [string]$Uuid) {
    if ($Db.Query('select 1 from working_set where uuid = ?', $Uuid).Count) { return }
    [void]$Db.Query('insert into working_set (id, uuid) select coalesce(max(id), 0) + 1, ? from working_set', $Uuid)
}

# ID to uuid.
function Get-WorkingSet($Db) {
    $set = New-Object 'System.Collections.Generic.SortedDictionary[int,string]'
    foreach ($row in $Db.Query('select id, uuid from working_set')) { $set[[int]$row[0]] = $row[1] }
    $set
}

# Drops the Tasks that lost their ID, adds those that lack one, and with -Renumber closes the gaps.
function Update-WorkingSet($Db, [switch]$Renumber) {
    $wanted = New-Object 'System.Collections.Generic.HashSet[string]'
    $sql = "select uuid from tasks where json_extract(data, '$.status') in ('$($InWorkingSet -join "','")')"
    foreach ($row in $Db.Query($sql)) { [void]$wanted.Add($row[0]) }
    $old = Get-WorkingSet $Db
    $new = New-Object 'System.Collections.Generic.SortedDictionary[int,string]'
    $last = 0
    foreach ($id in $old.Keys) {
        if (-not $wanted.Remove($old[$id])) { continue }
        $last = if ($Renumber) { $last + 1 } else { $id }
        $new[$last] = $old[$id]
    }
    foreach ($uuid in $wanted) { $new[++$last] = $uuid }
    foreach ($id in $old.Keys) {
        if (-not $new.ContainsKey($id)) { [void]$Db.Query('delete from working_set where id = ?', "$id") }
    }
    foreach ($id in $new.Keys) {
        if (-not $old.ContainsKey($id) -or $old[$id] -cne $new[$id]) {
            [void]$Db.Query('insert or replace into working_set (id, uuid) values (?, ?)', "$id", $new[$id])
        }
    }
}

# The operations since the last UndoPoint that have not been synced, the newest first.
function Get-UndoOperations($Db) {
    $rows = $Db.Query(@'
select o.id, k.key, json_extract(k.value, '$.uuid'), json_extract(k.value, '$.property'),
       json_extract(k.value, '$.old_value'), json_extract(k.value, '$.value')
from operations o
left join json_each(case when json_type(o.data) = 'object' then o.data else '{}' end) k
where not o.synced
  and o.id >= coalesce((select max(id) from operations where data = '"UndoPoint"' and not synced), 0)
order by o.id desc
'@)
    foreach ($row in $rows) {
        [pscustomobject]@{ Id = $row[0]; Kind = $row[1]; Uuid = $row[2]; Property = $row[3]; Old = $row[4]; New = $row[5] }
    }
}

# Takes back what Get-UndoOperations returned, inside a transaction.
function Undo-Operations($Db, $Operations) {
    foreach ($operation in $Operations) {
        $uuid = $operation.Uuid
        switch -CaseSensitive ($operation.Kind) {
            'Create' { [void]$Db.Query('delete from tasks where uuid = ?', $uuid) }
            'Delete' {
                [void]$Db.Query("insert or replace into tasks (uuid, data) select ?, json_extract(data, '$.Delete.old_task')
                    from operations where id = ?", $uuid, $operation.Id)
            }
            'Update' {
                $map = Get-TaskMap $Db $uuid
                if ($null -eq $map) { break }
                if ($null -eq $operation.Old) { [void]$map.Remove($operation.Property) }
                else { $map[$operation.Property] = $operation.Old }
                Save-Row $Db $uuid $map
            }
        }
        [void]$Db.Query('delete from operations where id = ?', $operation.Id)
    }
    Update-WorkingSet $Db
}
