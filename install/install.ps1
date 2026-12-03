# Installs xkit on Windows: downloads the release, checks it against the SHA256SUMS of the release, then
# `xkit self install` puts it into %USERPROFILE%\.local\bin and that on the Path of the user. Windows PowerShell 5.1
# runs it too.
#
#   irm https://xkit.build/install.ps1 | iex
#
# XKIT_VERSION installs that release instead of the newest, XKIT_RELEASES takes them from a mirror laid out like
# https://github.com/xkit-build/xkit/releases, XKIT_INSTALL_DIR is the directory.
$ErrorActionPreference = 'Stop'

function Install-Xkit {
    $releases = 'https://github.com/xkit-build/xkit/releases'
    if ($env:XKIT_RELEASES) { $releases = $env:XKIT_RELEASES.TrimEnd('/') }

    $base = "$releases/latest/download"
    if ($env:XKIT_VERSION) { $base = "$releases/download/v$($env:XKIT_VERSION.TrimStart('v'))" }

    # the release for x86_64, Windows on ARM runs it emulated
    $target = 'x86_64-pc-windows-msvc'
    $archive = "xkit-$target.zip"

    # Windows PowerShell 5.1 starts without TLS 1.2, and its progress bar slows downloads down a lot
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'

    $temporary = Join-Path ([IO.Path]::GetTempPath()) ("xkit-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temporary | Out-Null

    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$archive" -OutFile (Join-Path $temporary $archive)
        Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile (Join-Path $temporary 'SHA256SUMS')

        $expected = $null
        foreach ($line in Get-Content (Join-Path $temporary 'SHA256SUMS')) {
            $fields = $line -split '\s+'
            if ($fields.Count -ge 2 -and $fields[1].TrimStart('*') -eq $archive) { $expected = $fields[0].ToLower() }
        }
        if (-not $expected) { throw "the SHA256SUMS of the release lists no $archive" }

        $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $temporary $archive)).Hash.ToLower()
        if ($actual -ne $expected) { throw "$archive does not match the SHA256SUMS of the release: $actual instead of $expected" }

        Expand-Archive -Path (Join-Path $temporary $archive) -DestinationPath $temporary
        & (Join-Path $temporary "xkit-$target\xkit.exe") self install @args
        if ($LASTEXITCODE -ne 0) { throw "xkit self install failed" }
    } finally {
        Remove-Item -Recurse -Force $temporary -ErrorAction SilentlyContinue
    }
}

Install-Xkit @args
