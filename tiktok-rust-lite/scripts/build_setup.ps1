param(
    [string]$OutExe = "",
    [string]$InstallerTargetDir = "",
    [switch]$SkipNpmCi
)

$ErrorActionPreference = "Stop"
$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $ProjectRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
}

if (-not $SkipNpmCi) {
    Write-Host "[0/3] Installing production-only bridge Node dependencies (npm ci --omit=dev)..."
    Push-Location (Join-Path $ProjectRoot "bridge\app")
    npm ci --omit=dev
    $npmEc = $LASTEXITCODE
    Pop-Location
    if ($npmEc -ne 0) { exit $npmEc }
}

# Icon/logo are the original app assets from assets/ (copper gear with the
# TikTok note). They are embedded into both exes via build.rs and packed
# into the installer for shortcuts. Fail fast with a clear message instead
# of a cryptic resource/include_bytes error mid-compile, and never fall
# back to generated/placeholder artwork.
$IconPath = Join-Path $ProjectRoot "assets\tiktok-rust-lite.ico"
$LogoPath = Join-Path $ProjectRoot "assets\tiktok-rust-lite-logo.png"
foreach ($asset in @($IconPath, $LogoPath)) {
    if (-not (Test-Path $asset)) {
        throw "Missing original icon/logo asset: $asset (restore it from the original source assets; do not generate replacement artwork)"
    }
}
$icoBytes = [IO.File]::ReadAllBytes($IconPath)
if ($icoBytes.Length -lt 6 -or $icoBytes[0] -ne 0 -or $icoBytes[1] -ne 0 -or
    $icoBytes[2] -ne 1 -or $icoBytes[3] -ne 0) {
    throw "Invalid icon asset (bad .ico magic): $IconPath"
}
$icoCount = [BitConverter]::ToUInt16($icoBytes, 4)
$icoSizes = @()
for ($i = 0; $i -lt $icoCount; $i++) {
    $w = $icoBytes[6 + $i * 16]; if ($w -eq 0) { $w = 256 }
    $icoSizes += [int]$w
}
foreach ($need in @(16, 24, 32, 48, 64, 128, 256)) {
    if ($icoSizes -notcontains $need) {
        throw "Icon asset $IconPath is missing the ${need}x${need} size (has: $($icoSizes -join ','))"
    }
}
$logoBytes = [IO.File]::ReadAllBytes($LogoPath)
$pngMagic = @(137, 80, 78, 71, 13, 10, 26, 10)
for ($i = 0; $i -lt 8; $i++) {
    if ($logoBytes[$i] -ne $pngMagic[$i]) {
        throw "Invalid logo asset (bad PNG magic): $LogoPath"
    }
}
Write-Host "Icon/logo assets OK (ico sizes: $($icoSizes -join ','))"

Write-Host "[1/3] Building tiktok-rust-lite.exe (release)..."
cargo build --release -p tiktok-studio-lite
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Fail the build instead of shipping an installer whose bridge cannot start
# or whose engine setup cannot extract the MediaSDK schema. Every file the
# app/engine setup needs beside the exe must be present before packing.
$RequiredPayloadFiles = @(
    "bridge\app\bridge.js",
    "bridge\app\protocol_core.js",
    "bridge\app\browser_source_preload.js",
    "bridge\app\runtime\preview_surface.js",
    "bridge\app\runtime\browser_source.js",
    "bridge\app\runtime\capture_guard.js",
    "bridge\app\runtime\visual_sources.js",
    "bridge\app\rpc\auth.js",
    "bridge\app\protocol\ipc_browser.js",
    "bridge\app\node_modules\protobufjs\package.json",
    "bridge\app\node_modules\protobufjs\index.js",
    "bridge\app\node_modules\long\package.json",
    "bridge\app\package.json",
    "scripts\extract_mediasdk_proto.js",
    "docs\SISI-SERVER.md",
    "docs\TIKTOK-SDK.md",
    "sdk\sdk-manifest.json",
    "assets\tiktok-rust-lite-logo.png",
    "assets\tiktok-rust-lite.ico",
    "NOTICE",
    "LICENSE"
)
foreach ($rel in $RequiredPayloadFiles) {
    if (-not (Test-Path (Join-Path $ProjectRoot $rel))) {
        throw "Incomplete package: required payload file missing: $rel (run npm ci in bridge\app first if this is a node_modules file)"
    }
}

Write-Host "[2/3] Packing embedded TTLB installer payload..."
$AppExe = Join-Path $ProjectRoot "target\release\tiktok-rust-lite.exe"
$PayloadPath = Join-Path $ProjectRoot "target\installer_payload.bin"

$Files = New-Object System.Collections.Generic.List[object]
function Add-PayloadFile([string]$AbsPath, [string]$RelPath) {
    # Proprietary TikTok/ByteDance binaries are never embedded: the engine
    # (MediaSDK etc.) is downloaded at install time and Authenticode-verified
    # by the installer instead. Only our own app exe may be an .exe here.
    if ($RelPath -match '\.(dll|node|asar|pak)$|mediasdk_proto\.json|^\.runtime/|^\.userdata/|__pycache__' -or
        ($RelPath -match '\.exe$' -and $RelPath -ne "tiktok-rust-lite.exe") -or
        ($RelPath -match '\.ico$' -and $RelPath -ne "assets/tiktok-rust-lite.ico")) {
        throw "Refused forbidden proprietary file in installer payload: $RelPath"
    }
    $Files.Add([pscustomobject]@{ Abs = $AbsPath; Rel = ($RelPath -replace '\\', '/') })
}

Add-PayloadFile $AppExe "tiktok-rust-lite.exe"
Add-PayloadFile (Join-Path $ProjectRoot "assets\tiktok-rust-lite-logo.png") "assets/tiktok-rust-lite-logo.png"
Add-PayloadFile (Join-Path $ProjectRoot "assets\tiktok-rust-lite.ico") "assets/tiktok-rust-lite.ico"
Add-PayloadFile (Join-Path $ProjectRoot "NOTICE") "NOTICE"
Add-PayloadFile (Join-Path $ProjectRoot "LICENSE") "LICENSE"
$readme = Join-Path $ProjectRoot "README.md"
if (Test-Path $readme) { Add-PayloadFile $readme "README.md" }
Add-PayloadFile (Join-Path $ProjectRoot "bridge\stage_runtime.ps1") "bridge/stage_runtime.ps1"
Add-PayloadFile (Join-Path $ProjectRoot "bridge\app\package.json") "bridge/app/package.json"
Add-PayloadFile (Join-Path $ProjectRoot "bridge\app\bridge.js") "bridge/app/bridge.js"
Add-PayloadFile (Join-Path $ProjectRoot "bridge\app\protocol_core.js") "bridge/app/protocol_core.js"
Add-PayloadFile (Join-Path $ProjectRoot "bridge\app\browser_source_preload.js") "bridge/app/browser_source_preload.js"
foreach ($sub in @("rpc", "protocol", "runtime")) {
    $SubDir = Join-Path $ProjectRoot "bridge\app\$sub"
    if (Test-Path $SubDir) {
        foreach ($f in (Get-ChildItem -Path $SubDir -Recurse -File)) {
            $rel = $f.FullName.Substring($ProjectRoot.Length + 1)
            Add-PayloadFile $f.FullName $rel
        }
    }
}
Add-PayloadFile (Join-Path $ProjectRoot "scripts\extract_mediasdk_proto.js") "scripts/extract_mediasdk_proto.js"
# Sisi live-event server is compiled into tiktok-rust-lite.exe itself and
# auto-starts with the app; its docs ship in the same installer package.
Add-PayloadFile (Join-Path $ProjectRoot "docs\SISI-SERVER.md") "docs/SISI-SERVER.md"
# TikTok SDK package manifest + inventory ship in the installer so the
# installed app documents exactly which official SDKs/features it carries
# (MediaSDK engine itself is downloaded from the official source at
# install time and Authenticode-verified, never redistributed).
Add-PayloadFile (Join-Path $ProjectRoot "docs\TIKTOK-SDK.md") "docs/TIKTOK-SDK.md"
Add-PayloadFile (Join-Path $ProjectRoot "sdk\sdk-manifest.json") "sdk/sdk-manifest.json"

$NodeMods = Join-Path $ProjectRoot "bridge\app\node_modules"
if (Test-Path $NodeMods) {
    foreach ($f in (Get-ChildItem -Path $NodeMods -Recurse -File)) {
        $rel = $f.FullName.Substring($ProjectRoot.Length + 1)
        $normRel = $rel -replace '\\', '/'
        # Pack only runtime JS/JSON files needed by protobufjs; skip docs, sourcemaps, TS types, tests, and .bin shims
        if ($normRel -match '(^|/)\.bin/|/tests?/|/docs?/|/cli/|\.(md|markdown|txt|map|d\.ts|ts|yml|yaml|tgz)$') {
            continue
        }
        Add-PayloadFile $f.FullName $rel
    }
}

$PackedRels = @($Files | ForEach-Object { $_.Rel })
foreach ($need in @(
    "tiktok-rust-lite.exe",
    "assets/tiktok-rust-lite.ico",
    "assets/tiktok-rust-lite-logo.png",
    "NOTICE",
    "LICENSE",
    "bridge/stage_runtime.ps1",
    "bridge/app/bridge.js",
    "bridge/app/runtime/preview_surface.js",
    "bridge/app/node_modules/protobufjs/index.js",
    "bridge/app/node_modules/protobufjs/package.json",
    "bridge/app/node_modules/long/package.json",
    "scripts/extract_mediasdk_proto.js",
    "docs/SISI-SERVER.md",
    "docs/TIKTOK-SDK.md",
    "sdk/sdk-manifest.json"
)) {
    if ($PackedRels -notcontains $need) {
        throw "Installer payload is incomplete: $need was not packed"
    }
}
if (-not ($PackedRels | Where-Object { $_ -match '^bridge/app/node_modules/long/.+\.js$' })) {
    throw "Installer payload is incomplete: no long runtime JS was packed"
}
if (-not ($PackedRels | Where-Object { $_ -match '^bridge/app/node_modules/protobufjs/src/.+\.js$' })) {
    throw "Installer payload is incomplete: no protobufjs src JS was packed"
}

# Serialize TTLB raw stream and compress with raw Deflate
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms, [System.Text.Encoding]::UTF8, $true)
$bw.Write([byte[]][System.Text.Encoding]::ASCII.GetBytes("TTLB"))
$bw.Write([uint32]$Files.Count)
foreach ($item in $Files) {
    $pathBytes = [System.Text.Encoding]::UTF8.GetBytes($item.Rel)
    $dataBytes = [System.IO.File]::ReadAllBytes($item.Abs)
    $bw.Write([uint32]$pathBytes.Length)
    $bw.Write($pathBytes)
    $bw.Write([uint32]$dataBytes.Length)
    $bw.Write($dataBytes)
}
$bw.Flush()
$rawBytes = $ms.ToArray()
$bw.Dispose()
$ms.Dispose()

$outFs = [System.IO.File]::Create($PayloadPath)
$deflate = New-Object System.IO.Compression.DeflateStream($outFs, [System.IO.Compression.CompressionLevel]::Optimal, $false)
$deflate.Write($rawBytes, 0, $rawBytes.Length)
$deflate.Dispose()

Write-Host ("      Packed {0} files ({1:N2} MB raw -> {2:N2} MB compressed)" -f $Files.Count, ($rawBytes.Length / 1MB), ((Get-Item $PayloadPath).Length / 1MB))

# Installer filename version comes from Cargo.toml [workspace.package] so
# it can never drift from the app version / workflow verify step again.
$CargoToml = Get-Content (Join-Path $ProjectRoot "Cargo.toml") -Raw
if ($CargoToml -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "Cannot read version from Cargo.toml" }
$AppVersion = $Matches[1]
Write-Host "[3/3] Building single-file TikTok-Rust-Lite-Setup-v$AppVersion.exe..."
$env:TTL_INSTALLER_PAYLOAD = $PayloadPath
$InstallerBuildArgs = @("build", "--release", "-p", "studio-installer")
$BuiltSetup = Join-Path $ProjectRoot "target\release\tiktok-rust-lite-setup.exe"
if (-not [string]::IsNullOrWhiteSpace($InstallerTargetDir)) {
    $InstallerTargetDir = [System.IO.Path]::GetFullPath((Join-Path $ProjectRoot $InstallerTargetDir))
    $InstallerBuildArgs += @("--target-dir", $InstallerTargetDir)
    $BuiltSetup = Join-Path $InstallerTargetDir "release\tiktok-rust-lite-setup.exe"
}
& cargo @InstallerBuildArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$FinalSetup = if ([string]::IsNullOrWhiteSpace($OutExe)) {
    Join-Path $ProjectRoot "target\release\TikTok-Rust-Lite-Setup-v$AppVersion.exe"
} else {
    $OutExe
}
Copy-Item -Path $BuiltSetup -Destination $FinalSetup -Force
$fi = Get-Item $FinalSetup
$hash = (Get-FileHash $FinalSetup -Algorithm SHA256).Hash
Write-Host ("DONE: {0} ({1:N2} MB, SHA256={2})" -f $fi.FullName, ($fi.Length / 1MB), $hash)
