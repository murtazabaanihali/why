# Run in Windows PowerShell 5.1 or PowerShell 7. Keep preferences local to this block.
[CmdletBinding()]
param([switch]$Source)

& {
    $ErrorActionPreference = 'Stop'
    if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
        throw 'Use install.sh on Linux or macOS.'
    }

    if ($Source) {
        if ($env:WHY_VERSION -or $env:WHY_INSTALL_DIR) {
            throw 'WHY_VERSION and WHY_INSTALL_DIR are for prebuilt releases only.'
        }
        if (-not (Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue)) {
            throw 'Install stable Rust and Cargo to build from source.'
        }
        Push-Location -LiteralPath $PSScriptRoot
        try {
            cargo install --locked --path . --bin why
            if ($LASTEXITCODE -ne 0) { throw "Cargo install failed (exit $LASTEXITCODE)." }
        } finally {
            Pop-Location
        }
        return
    }

    $releases = 'https://github.com/murtazabaanihali/why/releases'
    if ($env:WHY_VERSION) {
        if ($env:WHY_VERSION -cnotmatch '\Av?([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)\z') {
            throw 'Expected WHY_VERSION like v0.1.0 or 0.1.0.'
        }
        $base = "$releases/download/v$($Matches[1])"
    } else {
        $base = "$releases/latest/download"
    }

    # Consult the machine environment, not the architecture of an emulated shell.
    $machine = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE', 'Machine')
    switch ($machine) {
        'AMD64' { $arch = 'x86_64' }
        'ARM64' { $arch = 'aarch64' }
        default { throw "Unsupported CPU: $machine" }
    }
    $archive = "why-$arch-pc-windows-msvc.zip"

    $dir = $env:WHY_INSTALL_DIR
    if (-not $dir) {
        if (-not $env:LOCALAPPDATA) { throw 'Set LOCALAPPDATA or WHY_INSTALL_DIR.' }
        $dir = Join-Path $env:LOCALAPPDATA 'Programs\why'
    }
    if ($dir -notmatch '^[A-Za-z]:[\\/]') { throw 'WHY_INSTALL_DIR must be an absolute local path.' }
    $dir = [IO.Path]::GetFullPath($dir)
    $dest = Join-Path $dir 'why.exe'
    if (Test-Path -LiteralPath $dest) {
        $item = Get-Item -LiteralPath $dest -Force
        if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing to replace a directory or link: $dest"
        }
    }
    $tmp = Join-Path $dir ('.why.' + [Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($tmp)
    try {
        $zipPath = Join-Path $tmp $archive
        foreach ($file in $archive, 'SHA256SUMS.txt') {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$file" -OutFile (Join-Path $tmp $file)
        }
        $digest = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $line = [IO.File]::ReadAllLines((Join-Path $tmp 'SHA256SUMS.txt')) |
            Where-Object { $_ -cmatch ('\A[0-9a-f]{64}  ' + [regex]::Escape($archive) + '\z') } |
            Select-Object -First 1
        if (-not $line) { throw "Missing checksum for $archive in SHA256SUMS.txt." }
        if ($line -cne "$digest  $archive") { throw 'SHA-256 checksum mismatch.' }

        # Extract just the expected member to a fixed path, never a path from the zip.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $exe = Join-Path $tmp 'why.exe'
        $zip = [IO.Compression.ZipFile]::OpenRead($zipPath)
        try {
            $entry = $zip.GetEntry('why.exe')
            if (-not $entry -or $entry.Length -eq 0) { throw 'Archive has no binary.' }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $exe)
        } finally {
            $zip.Dispose()
        }
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($exe, $dest, (Join-Path $tmp 'old.exe'))
        } else {
            [IO.File]::Move($exe, $dest)
        }
        Write-Host "Installed $dest`nPATH was not modified."
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force
    }
}
