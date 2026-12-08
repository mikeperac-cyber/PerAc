[CmdletBinding()]
param(
    [string]$Version = $env:PERAC_VERSION,
    [string]$Repo = $env:PERAC_REPO,
    [string]$InstallDir = $env:PERAC_INSTALL_DIR
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($Repo)) {
    $Repo = "mikeperac-cyber/PerAc"
}
if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = "latest"
}
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $localAppData = [Environment]::GetFolderPath("LocalApplicationData")
    if ([string]::IsNullOrWhiteSpace($localAppData)) {
        $localAppData = $env:LOCALAPPDATA
    }
    $InstallDir = Join-Path $localAppData "PerAc\bin"
}

if (-not [Environment]::Is64BitOperatingSystem) {
    throw "Unsupported Windows architecture: 64-bit Windows is required."
}

$arch = if ($env:PROCESSOR_ARCHITECTURE -eq "x86" -and $env:PROCESSOR_ARCHITEW6432) {
    $env:PROCESSOR_ARCHITEW6432
} else {
    $env:PROCESSOR_ARCHITECTURE
}
if ($arch -ne "AMD64" -and $arch -ne "ARM64") {
    throw "Unsupported processor architecture: $arch"
}

$target = "x86_64-pc-windows-msvc"
$archiveName = "perac-$target.zip"

if ($Version -eq "latest") {
    $baseUrl = "https://github.com/$Repo/releases/latest/download"
} else {
    $tag = if ($Version.StartsWith("v")) { $Version } else { "v$Version" }
    $baseUrl = "https://github.com/$Repo/releases/download/$tag"
}

# Ensure TLS 1.2 is enabled in Windows PowerShell 5.1.
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("perac-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

try {
    $archivePath = Join-Path $tmpDir $archiveName
    $checksumsPath = Join-Path $tmpDir "checksums.txt"

    Write-Host "Downloading $archiveName from $baseUrl..."
    Invoke-WebRequest -Uri "$baseUrl/$archiveName" -OutFile $archivePath -UseBasicParsing
    Invoke-WebRequest -Uri "$baseUrl/checksums.txt" -OutFile $checksumsPath -UseBasicParsing

    $expectedHash = $null
    foreach ($line in Get-Content -Path $checksumsPath) {
        if ($line -match '^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$') {
            $entryName = $matches[2].Trim()
            if ($entryName.StartsWith("./")) {
                $entryName = $entryName.Substring(2)
            }
            if ($entryName -eq $archiveName) {
                $expectedHash = $matches[1].ToLowerInvariant()
                break
            }
        }
    }

    if (-not $expectedHash) {
        throw "Checksum entry for $archiveName was not found in checksums.txt."
    }

    $actualHash = (Get-FileHash -Path $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) {
        throw "SHA-256 checksum mismatch for $archiveName (expected $expectedHash, got $actualHash)."
    }

    $extractDir = Join-Path $tmpDir "extract"
    Expand-Archive -Path $archivePath -DestinationPath $extractDir -Force

    $binarySrc = Join-Path $extractDir "perac.exe"
    if (-not (Test-Path -Path $binarySrc -PathType Leaf)) {
        throw "Archive $archiveName did not contain perac.exe."
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $binaryDest = Join-Path $InstallDir "perac.exe"
    Copy-Item -Path $binarySrc -Destination $binaryDest -Force

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $userEntries = @()
    if (-not [string]::IsNullOrWhiteSpace($userPath)) {
        $userEntries = $userPath -split ";" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    }
    $normalizedInstall = $InstallDir.TrimEnd("\")
    $alreadyInUserPath = $userEntries | Where-Object { $_.TrimEnd("\").Equals($normalizedInstall, [StringComparison]::OrdinalIgnoreCase) }
    if (-not $alreadyInUserPath) {
        $newUserPath = if ([string]::IsNullOrWhiteSpace($userPath)) {
            $InstallDir
        } else {
            "$userPath;$InstallDir"
        }
        [Environment]::SetEnvironmentVariable("Path", $newUserPath, "User")
        Write-Host "Added $InstallDir to your User PATH."
    }

    $sessionEntries = ($env:Path -split ";") | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    $inSessionPath = $sessionEntries | Where-Object { $_.TrimEnd("\").Equals($normalizedInstall, [StringComparison]::OrdinalIgnoreCase) }
    if (-not $inSessionPath) {
        $env:Path = "$InstallDir;$env:Path"
    }

    Write-Host "Installed perac to $binaryDest (SHA-256 verified)."
    & $binaryDest --version
} finally {
    if (Test-Path -Path $tmpDir) {
        Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
