# dots installer: irm https://raw.githubusercontent.com/ofirgall/dotrobot/main/install.ps1 | iex
#
# Environment:
#   DOTS_VERSION        release tag to install (for example v1.0.0); default is the latest release
#   DOTS_INSTALL_DIR    where to put dots.exe; default %LOCALAPPDATA%\dots\bin
#   DOTS_DOWNLOAD_BASE  directory URL holding the assets and SHA256SUMS; for tests
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Install-Dots {
    $repo = 'ofirgall/dotrobot'
    $asset = 'dots-x86_64-pc-windows-msvc.zip'

    if ($env:DOTS_DOWNLOAD_BASE) {
        $base = $env:DOTS_DOWNLOAD_BASE.TrimEnd('/')
    } elseif ($env:DOTS_VERSION) {
        $base = "https://github.com/$repo/releases/download/$($env:DOTS_VERSION)"
    } else {
        $base = "https://github.com/$repo/releases/latest/download"
    }

    if ($env:DOTS_INSTALL_DIR) {
        $installDir = $env:DOTS_INSTALL_DIR
    } else {
        $installDir = Join-Path $env:LOCALAPPDATA 'dots\bin'
    }

    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("dots-install-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host 'dots installer: note: Windows support is a preview in v1.0.0 (not verified on a real machine yet)'
        Write-Host "dots installer: downloading $asset from $base"
        Invoke-WebRequest -Uri "$base/$asset" -OutFile (Join-Path $tmp $asset) -UseBasicParsing
        Invoke-WebRequest -Uri "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS') -UseBasicParsing

        # Lines are "<hash>  <name>"; a "*" before the name marks binary mode.
        $expected = $null
        foreach ($line in Get-Content (Join-Path $tmp 'SHA256SUMS')) {
            $parts = $line.Trim() -split '\s+', 2
            if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $asset) {
                $expected = $parts[0].ToLowerInvariant()
                break
            }
        }
        if (-not $expected) {
            throw "$asset is not listed in SHA256SUMS; nothing was installed"
        }
        $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp $asset)).Hash.ToLowerInvariant()
        if ($expected -ne $actual) {
            throw "checksum mismatch for $asset (expected $expected, got $actual); nothing was installed"
        }
        Write-Host 'dots installer: checksum ok'

        $unpacked = Join-Path $tmp 'x'
        Expand-Archive -Path (Join-Path $tmp $asset) -DestinationPath $unpacked
        $exe = Join-Path $unpacked 'dots.exe'
        if (-not (Test-Path $exe)) {
            throw "$asset does not contain dots.exe; nothing was installed"
        }

        New-Item -ItemType Directory -Force -Path $installDir | Out-Null
        Copy-Item -Force $exe (Join-Path $installDir 'dots.exe')
        Write-Host "dots installer: installed $(Join-Path $installDir 'dots.exe')"

        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $entries = @()
        if ($userPath) { $entries = @($userPath -split ';' | Where-Object { $_ }) }
        if ($entries -notcontains $installDir) {
            $newPath = ($entries + $installDir) -join ';'
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
            Write-Host "dots installer: added $installDir to your user PATH; open a new terminal to use dots"
        }
        if (($env:Path -split ';') -notcontains $installDir) {
            $env:Path = "$env:Path;$installDir"
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
}

Install-Dots
