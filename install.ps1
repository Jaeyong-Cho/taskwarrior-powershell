# Installs the latest task.exe for the current user, or updates it, without administrator rights:
#   irm https://raw.githubusercontent.com/Jaeyong-Cho/taskwarrior-powershell/release/install.ps1 | iex
param([string]$From = 'https://github.com/Jaeyong-Cho/taskwarrior-powershell/releases/latest/download')

# Called on the last line, so a download that is cut off runs nothing.
function Install-Task([string]$From) {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # it slows downloads down in Windows PowerShell
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $asset = 'task-windows-x64.exe'
    $directory = Join-Path $env:LOCALAPPDATA 'Programs\taskwarrior-powershell'
    $program = Join-Path $directory 'task.exe'
    $download = "$program.download"
    [void][IO.Directory]::CreateDirectory($directory)

    Write-Host 'Downloading task.exe...'
    try {
        Invoke-WebRequest "$From/$asset" -OutFile $download -UseBasicParsing
        Invoke-WebRequest "$From/$asset.sha256" -OutFile "$download.sha256" -UseBasicParsing
        $expected = ([IO.File]::ReadAllText("$download.sha256") -split '\s+')[0]
        if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $expected) {
            throw 'The download does not match its checksum, so nothing was installed. Try again.'
        }
        Move-Item -LiteralPath $download -Destination $program -Force
    }
    finally {
        Remove-Item -LiteralPath $download, "$download.sha256" -Force -ErrorAction SilentlyContinue
    }

    # Through the registry, since [Environment] would replace %NAME% in the other entries.
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $entries = @($path -split ';' | Where-Object { $_ })
        if ($entries -notcontains $directory) {
            $key.SetValue('Path', (($entries + $directory) -join ';'), 'ExpandString')
            # Setting a variable, even to nothing, tells the running programs to read them anew.
            [Environment]::SetEnvironmentVariable('TASK_INSTALLED', $null, 'User')
        }
    }
    finally { $key.Dispose() }
    if ($env:Path -split ';' -notcontains $directory) { $env:Path = "$env:Path;$directory" }

    Write-Host "Installed $program"
    $first = Get-Command task -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($first -and $first.Source -ne $program) {
        Write-Warning "'task' runs another program, which is earlier in PATH: $($first.Source)"
    }
    else { Write-Host "Run 'task' here or in a new window." }
}

Install-Task $From
