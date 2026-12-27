# From the raw arguments to a command, its targets and its modifications.

$Commands = 'add', 'modify', 'start', 'stop', 'done', 'delete', 'annotate', 'denotate', 'undo', 'export'

# What the official program calls its attributes, so that a short name means the same here.
$AttributeNames = 'depends', 'description', 'due', 'end', 'entry', 'id', 'imask', 'last', 'limit', 'mask', 'modified',
    'parent', 'priority', 'project', 'recur', 'rtype', 'scheduled', 'start', 'status', 'tags', 'template', 'until',
    'urgency', 'uuid', 'wait'
$DateAttributes = 'due', 'scheduled', 'wait', 'until'
$SupportedAttributes = $DateAttributes + 'depends', 'priority', 'project'

$VirtualTags = 'ACTIVE', 'ANNOTATED', 'BLOCKED', 'BLOCKING', 'CHILD', 'COMPLETED', 'DELETED', 'DUE', 'DUETODAY',
    'INSTANCE', 'ITERATIVE', 'LATEST', 'MONTH', 'ORPHAN', 'OVERDUE', 'PARENT', 'PENDING', 'PRIORITY', 'PROJECT',
    'QUARTER', 'READY', 'SCHEDULED', 'TAGGED', 'TEMPLATE', 'TODAY', 'TOMORROW', 'UDA', 'UNBLOCKED', 'UNTIL',
    'WAITING', 'WEEK', 'YEAR', 'YESTERDAY'

$IdPattern = '^\d{1,7}$'
$UuidPattern = '^[0-9a-f]{8}(-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})?$'

# The arguments of `task` as strings, as they were typed. PowerShell turns 007 into a number and 1,2
# into an array, and it takes a bare `--` away.
function Get-TaskArgument($Invocation, $Arguments) {
    $strings = New-Object 'System.Collections.Generic.List[string]'
    foreach ($argument in $Arguments) {
        if ($null -eq $argument) { continue }
        if ($argument -is [array]) { $strings.Add((@($argument | ForEach-Object { $_.psobject.ToString() }) -join ',')) }
        else { $strings.Add($argument.psobject.ToString()) }
    }
    if ($Invocation.Line) {
        $text = $Invocation.Line.Substring($Invocation.OffsetInLine - 1)
        $command = [Management.Automation.Language.Parser]::ParseInput($text, [ref]$null, [ref]$null).Find(
            { param($node) $node -is [Management.Automation.Language.CommandAst] }, $true)
        $index = 0
        foreach ($element in @($command.CommandElements) | Select-Object -Skip 1) {
            if ($element.Extent.Text -ceq '--') {
                $strings.Insert([Math]::Min($index, $strings.Count), '--')
                break
            }
            # A splatted array keeps its own `--`, and has no known length.
            if ($element.Splatted) { break }
            $index += if ($element -is [Management.Automation.Language.CommandParameterAst] -and $element.Argument) { 2 } else { 1 }
        }
    }
    , $strings.ToArray()
}

# Splits off the rc. overrides, then finds the command and its targets.
function Split-CommandLine([string[]]$Arguments) {
    $overrides = New-Object 'System.Collections.Generic.Dictionary[string,string]'
    $rest = New-Object 'System.Collections.Generic.List[string]'
    $literal = $false
    foreach ($argument in $Arguments) {
        if (-not $literal -and $argument -cmatch '^rc(\.[^:=]+)?[:=](.*)$') {
            $name = if ($Matches[1]) { $Matches[1].Substring(1) } else { 'rc' }
            $overrides[$name] = $Matches[2]
            continue
        }
        if ($argument -ceq '--') { $literal = $true }
        $rest.Add($argument)
    }
    $position = -1
    for ($i = 0; $i -lt $rest.Count; $i++) {
        if ($Commands -ccontains $rest[$i]) { $position = $i; break }
    }
    if ($position -lt 0) { throw "No supported command. The commands are: $($Commands -join ', ')." }
    $targets = @(
        for ($i = 0; $i -lt $position; $i++) {
            foreach ($target in $rest[$i].Split(',')) {
                if ($target -cmatch '^(\d{1,7})-(\d{1,7})$') { [int]$Matches[1]..[int]$Matches[2] | ForEach-Object { "$_" } }
                elseif ($target -cmatch $IdPattern -or $target -match $UuidPattern) { $target.ToLowerInvariant() }
                else { throw "'$($rest[$i])' is not an ID or a UUID. Filters are not supported yet." }
            }
        }
    )
    @{
        Command   = $rest[$position]
        Targets   = $targets
        Words     = @($rest | Select-Object -Skip ($position + 1))
        Overrides = $overrides
    }
}

function Remove-Quotes([string]$Text) {
    if ($Text.Length -ge 2 -and $Text[0] -eq $Text[$Text.Length - 1] -and ($Text[0] -eq '"' -or $Text[0] -eq "'")) {
        return $Text.Substring(1, $Text.Length - 2)
    }
    $Text
}

# Reads what follows the command: tags and attributes in order, and the other words as one text.
# Everything is checked here, before anything is written.
function Read-Modification([string[]]$Words, [string]$Command, $Config, [DateTime]$Now) {
    $changes = New-Object 'System.Collections.Generic.List[object]'
    $text = New-Object 'System.Collections.Generic.List[string]'
    $names = $AttributeNames + @($Config.Keys | Where-Object { $_ -cmatch '^uda\.([^.]+)\.type$' } |
            ForEach-Object { $_.Split('.')[1] } | Where-Object { $_ -cne 'priority' })
    $literal = $false
    foreach ($word in $Words) {
        if (-not $literal) {
            if ($word -ceq '--') { $literal = $true; continue }
            # A new Task has no tag to remove, so there -word is text.
            if ($word -cmatch '^([+-])([\p{L}_][^\s+\-*/()<>^!%=~:]*)$' -and ($Matches[1] -ceq '+' -or $Command -cne 'add')) {
                $sign, $tag = $Matches[1], $Matches[2]
                if ($VirtualTags -ccontains $tag) { throw "Virtual tags (including '$tag') are reserved and may not be added or removed." }
                $changes.Add(@{ Tag = $tag; Add = $sign -ceq '+' })
                continue
            }
            if ($word -cmatch '(?s)^([A-Za-z_]+)(\.[A-Za-z]+)?(?:::|:=|:|=)(.*)$') {
                $written, $modifier, $value = $Matches[1], $Matches[2], $Matches[3]
                $found = @($names | Where-Object { $_ -ceq $written })
                if (-not $found -and $written.Length -ge 2) {
                    $found = @($names | Where-Object { $_.StartsWith($written, [StringComparison]::Ordinal) })
                }
                if ($found.Count -eq 1) {
                    $name = $found[0]
                    if ($modifier -or $SupportedAttributes -cnotcontains $name) {
                        throw "'$word': the attribute '$name$modifier' is not supported. Put -- before text that looks like it."
                    }
                    $value = Remove-Quotes $value
                    if ($value -cne '') {
                        if ($DateAttributes -ccontains $name) { $value = ConvertTo-Epoch $value $Now }
                        elseif ($name -ceq 'priority' -and 'H', 'M', 'L' -cnotcontains $value) {
                            throw "The 'priority' attribute does not allow a value of '$value'."
                        }
                    }
                    $changes.Add(@{ Name = $name; Value = $value })
                    continue
                }
            }
            if ($word -cmatch '^/[^/]*/[^/]*/g?$') { throw "'$word': substitution is not supported. Put -- before text that looks like it." }
        }
        if ($word.Trim()) { $text.Add($word.Trim()) }
    }
    @{ Changes = $changes; Text = Remove-Quotes ($text -join ' ') }
}

# A date as the database stores it: seconds since 1970, read in the local time zone.
function ConvertTo-Epoch([string]$Text, [DateTime]$Now) {
    $today = $Now.Date
    $weekdays = @([Enum]::GetNames([DayOfWeek]) | Where-Object {
            $Text.Length -ge 3 -and $_.StartsWith($Text, [StringComparison]::OrdinalIgnoreCase) })
    $date = $null
    if ($Text -ceq 'now') { $date = $Now }
    elseif ($Text -ceq 'today') { $date = $today }
    elseif ($Text -ceq 'tomorrow') { $date = $today.AddDays(1) }
    elseif ($Text -ceq 'eom') { $date = $today.AddDays(1 - $today.Day).AddMonths(1).AddSeconds(-1) }
    elseif ($Text -ceq 'eoy') { $date = (New-Object DateTime ($today.Year + 1), 1, 1).AddSeconds(-1) }
    elseif ($weekdays.Count -eq 1) {
        $days = ([int][DayOfWeek]$weekdays[0] - [int]$today.DayOfWeek + 7) % 7
        $date = $today.AddDays($(if ($days) { $days } else { 7 }))
    }
    elseif ($Text -cmatch '^(\d{1,4})(d|days?|w|wks?|weeks?)$') {
        # Elapsed time, not calendar days, as the official program counts it.
        $days = [int]$Matches[1] * $(if ($Matches[2][0] -ceq 'w') { 7 } else { 1 })
        return "$((ConvertTo-UnixTime $Now) + 86400 * $days)"
    }
    else {
        $formats = [string[]]('yyyy-MM-dd', "yyyy-MM-dd'T'HH:mm", "yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd'T'HH:mm'Z'",
            "yyyy-MM-dd'T'HH:mm:ss'Z'", "yyyy-MM-dd'T'HH:mmzzz", "yyyy-MM-dd'T'HH:mm:sszzz", "yyyyMMdd'T'HHmmss'Z'")
        $parsed = [DateTimeOffset]::MinValue
        $culture = [Globalization.CultureInfo]::InvariantCulture
        foreach ($format in $formats) {
            $zone = if ($format.EndsWith("'Z'")) { 'AssumeUniversal' } else { 'AssumeLocal' }
            if ([DateTimeOffset]::TryParseExact($Text, $format, $culture, $zone, [ref]$parsed)) {
                return "$($parsed.ToUnixTimeSeconds())"
            }
        }
        throw "'$Text' is not a supported date. Use an ISO date, now, today, tomorrow, a weekday, eom, eoy, or an offset such as 3d or 2w."
    }
    "$(ConvertTo-UnixTime $date)"
}

function ConvertTo-UnixTime([DateTime]$Local) {
    ([DateTimeOffset]$Local).ToUnixTimeSeconds()
}
