param([string]$EasyTierZip)

$ErrorActionPreference = 'Stop'
$oldTemp, $oldTmp = $env:TEMP, $env:TMP
if ($EasyTierZip) {
    $EasyTierZip = (Resolve-Path -LiteralPath $EasyTierZip).Path
}
Push-Location $PSScriptRoot
try {
    $env:TEMP = $env:TMP = (New-Item -ItemType Directory -Force '.temp/build').FullName
    $hash = '27af91e270e554709b048bd32327fefd2dfce5062ae1e8701af7550c6f525f84'
    $package = 'easytier-windows-x86_64'
    if (!$EasyTierZip) {
        $archive = "$package-v2.6.4.zip"
        $EasyTierZip = Join-Path $env:TEMP $archive
        if (!(Test-Path -LiteralPath $EasyTierZip) -or (Get-FileHash -LiteralPath $EasyTierZip -Algorithm SHA256).Hash -ne $hash) {
            Invoke-WebRequest -Uri "https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/$archive" -OutFile $EasyTierZip
        }
    }
    if ((Get-FileHash -LiteralPath $EasyTierZip -Algorithm SHA256).Hash -ne $hash) {
        throw 'Invalid SHA256 for EasyTier 2.6.4 Windows x86_64 archive.'
    }
    cargo build --locked --release --target-dir target
    if ($LASTEXITCODE) { throw 'Plugin build failed' }
    $sdk = (Resolve-Path -LiteralPath '../Meridian/crates/sdk').Path
    cargo build --locked --release --target-dir (Join-Path $PSScriptRoot 'target') --manifest-path (Join-Path $sdk 'Cargo.toml') --features lan --bin lan_adapter
    if ($LASTEXITCODE) { throw 'Virtual LAN adapter build failed' }
    $destination = 'dist/easytier'
    $runtime = (New-Item -ItemType Directory -Force (Join-Path $destination 'easytier')).FullName
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($EasyTierZip)
    try {
        foreach ($name in 'easytier-core.exe', 'easytier-cli.exe') {
            $entry = $zip.GetEntry("$package/$name")
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $runtime $name), $true)
        }
    } finally {
        $zip.Dispose()
    }
    # easytier-core imports Packet.dll even with --no-tun. Ship the signed WinPcap userspace DLL.
    Copy-Item -LiteralPath 'third_party/winpcap/Packet.dll', 'third_party/winpcap/LICENSE.txt' -Destination $runtime -Force
    Copy-Item -LiteralPath 'LICENSE' -Destination "$destination/LICENSE-Meridian.txt" -Force
    Copy-Item -LiteralPath 'LICENSE-EasyTier.txt', 'THIRD-PARTY.txt', 'THIRD-PARTY-Rust.txt' -Destination $destination -Force
    Copy-Item -LiteralPath 'plugin.toml', 'icon.png', 'target/release/meridian_easytier.exe' -Destination $destination -Force
    Copy-Item -LiteralPath 'target/release/lan_adapter.exe', (Join-Path $sdk 'wintun/wintun.dll'), (Join-Path $sdk 'wintun/LICENSE.txt') -Destination $destination -Force
    New-Item -ItemType Directory -Force "$destination/lang" | Out-Null
    Copy-Item -LiteralPath 'lang/en.toml', 'lang/zh.toml' -Destination "$destination/lang" -Force
    $archivePath = 'dist/Meridian-EasyTier-windows-x64.zip'
    Compress-Archive -LiteralPath $destination -DestinationPath $archivePath -Force
    Write-Host (Resolve-Path $archivePath)
} finally {
    $env:TEMP, $env:TMP = $oldTemp, $oldTmp
    Pop-Location
}
