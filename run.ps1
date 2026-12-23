# Downloads the latest `speedtester` Windows `x86_64` release binary into a temporary file, runs
# the binary with any given arguments, and deletes the file on exit.
#
#   irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.ps1 | iex
#   $script = irm https://raw.githubusercontent.com/MrAdhit/speedtester/main/run.ps1
#   & ([scriptblock]::Create($script)) Tokyo --servers 1

# Run inside a script block so variables stay out of the caller's session when invoked with `iex`.
& {
    $ErrorActionPreference = "Stop"
    # Disable the progress bar because the progress bar slows `Invoke-WebRequest` in Windows
    # PowerShell.
    $ProgressPreference = "SilentlyContinue"

    $downloadUrl = "https://github.com/MrAdhit/speedtester/releases/latest/download/speedtester-x86_64-pc-windows-msvc.exe"
    $program = Join-Path ([IO.Path]::GetTempPath()) "speedtester-$([guid]::NewGuid()).exe"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $downloadUrl -OutFile $program
        & $program @args
    }
    finally {
        Remove-Item -LiteralPath $program -Force -ErrorAction SilentlyContinue
    }
} @args
