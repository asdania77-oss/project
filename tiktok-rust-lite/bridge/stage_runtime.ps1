param(
    [string]$SourceDir = "",
    [string]$ProjectRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path,
    [switch]$ForceRestage
)

$ErrorActionPreference = "Stop"

function Parse-SemverTuple([string]$Raw) {
    if ([string]::IsNullOrWhiteSpace($Raw)) { return $null }
    $clean = $Raw.Trim().TrimStart('v', 'V')
    if ($clean -match '^(\d+)\.(\d+)\.(\d+)') {
        return ,@([int]$Matches[1], [int]$Matches[2], [int]$Matches[3])
    }
    return $null
}

function Compare-SemverTuple($A, $B) {
    for ($i = 0; $i -lt 3; $i++) {
        $av = if ($A) { $A[$i] } else { 0 }
        $bv = if ($B) { $B[$i] } else { 0 }
        if ($av -ne $bv) { return $av.CompareTo($bv) }
    }
    return 0
}

function Resolve-VersionDirInBase([string]$BaseDir) {
    if ([string]::IsNullOrWhiteSpace($BaseDir)) { return $null }
    if (Test-Path (Join-Path $BaseDir "TikTok LIVE Studio.exe")) {
        return (Resolve-Path $BaseDir).Path
    }
    if (-not (Test-Path $BaseDir -PathType Container)) { return $null }

    $launcherCfg = Join-Path $BaseDir "launcher_config.json"
    if (Test-Path $launcherCfg) {
        try {
            $cfg = Get-Content -Raw -Encoding UTF8 $launcherCfg | ConvertFrom-Json
            if ($cfg -and $cfg.cur_path) {
                $cand = Join-Path $BaseDir ([string]$cfg.cur_path).Trim()
                if (Test-Path (Join-Path $cand "TikTok LIVE Studio.exe")) {
                    return (Resolve-Path $cand).Path
                }
            }
        } catch {}
    }

    $bestDir = $null
    $bestVer = $null
    foreach ($sub in (Get-ChildItem -Path $BaseDir -Directory -ErrorAction SilentlyContinue)) {
        if (-not (Test-Path (Join-Path $sub.FullName "TikTok LIVE Studio.exe"))) { continue }
        $ver = $null
        $pkg = Join-Path $sub.FullName "resources\app\package.json"
        if (Test-Path $pkg) {
            try {
                $pj = Get-Content -Raw -Encoding UTF8 $pkg | ConvertFrom-Json
                $ver = Parse-SemverTuple ([string]$pj.version)
            } catch {}
        }
        if (-not $ver) { $ver = Parse-SemverTuple $sub.Name }
        if (-not $bestDir -or (Compare-SemverTuple $ver $bestVer) -gt 0) {
            $bestDir = $sub.FullName
            $bestVer = $ver
        }
    }
    return $bestDir
}

function Resolve-TikTokSourceDir([string]$Requested) {
    if (-not [string]::IsNullOrWhiteSpace($Requested)) {
        $resolved = Resolve-VersionDirInBase $Requested
        if ($resolved) { return $resolved }
        throw "TikTok LIVE Studio not found at $Requested"
    }
    if (-not [string]::IsNullOrWhiteSpace($env:TTL_SOURCE_DIR)) {
        $resolved = Resolve-VersionDirInBase $env:TTL_SOURCE_DIR
        if ($resolved) { return $resolved }
        throw "TikTok LIVE Studio not found at TTL_SOURCE_DIR ($($env:TTL_SOURCE_DIR))"
    }
    $roots = @(
        "C:\Program Files\TikTok LIVE Studio",
        "C:\Program Files (x86)\TikTok LIVE Studio"
    )
    if ($env:LOCALAPPDATA) {
        $roots += (Join-Path $env:LOCALAPPDATA "Programs\TikTok LIVE Studio")
        $roots += (Join-Path $env:LOCALAPPDATA "TikTok LIVE Studio")
    }
    foreach ($r in $roots) {
        $found = Resolve-VersionDirInBase $r
        if ($found) { return $found }
    }
    throw "TikTok LIVE Studio installation not found. Install TikTok LIVE Studio or set TTL_SOURCE_DIR."
}

function Detect-InstalledVersion([string]$VerDir) {
    $pkg = Join-Path $VerDir "resources\app\package.json"
    if (Test-Path $pkg) {
        try {
            $pj = Get-Content -Raw -Encoding UTF8 $pkg | ConvertFrom-Json
            $t = Parse-SemverTuple ([string]$pj.version)
            if ($t) { return "$($t[0]).$($t[1]).$($t[2])" }
        } catch {}
    }
    $leaf = Split-Path -Leaf $VerDir
    $t2 = Parse-SemverTuple $leaf
    if ($t2) { return "$($t2[0]).$($t2[1]).$($t2[2])" }
    throw "Unable to detect TikTok LIVE Studio version in $VerDir"
}

function Remove-JunctionSafe([string]$PathToRemove) {
    if (Test-Path -LiteralPath $PathToRemove) {
        $item = Get-Item -LiteralPath $PathToRemove -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            cmd /c rmdir "$PathToRemove" | Out-Null
        }
    }
}

function Copy-DirStandalone([string]$SrcDir, [string]$DstDir, [bool]$ForceCopy) {
    if (-not (Test-Path -LiteralPath $SrcDir)) { return }
    # Upgrade any legacy directory junction to a real standalone directory copy
    $wasJunction = $false
    if (Test-Path -LiteralPath $DstDir) {
        $item = Get-Item -LiteralPath $DstDir -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            cmd /c rmdir "$DstDir" | Out-Null
            $wasJunction = $true
        }
    }
    if ($ForceCopy -or $wasJunction -or -not (Test-Path -LiteralPath $DstDir)) {
        if (Test-Path -LiteralPath $DstDir) {
            Remove-Item -LiteralPath $DstDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        Copy-Item -Path $SrcDir -Destination $DstDir -Recurse -Force
    }
}

$SourceDir = Resolve-TikTokSourceDir $SourceDir
$DetectedVersion = Detect-InstalledVersion $SourceDir
# Verify both native Browser Source binaries before modifying an existing runtime.
$BrowserFiles = @(
    "capture_service_client.dll",
    "resources\app\electron\sdk\lib\MediaSDK_V2\plugins\browser_visual_source.dll"
)
$BrowserHashes = @{}
foreach ($rel in $BrowserFiles) {
    $src = Join-Path $SourceDir $rel
    $item = Get-Item -LiteralPath $src
    if ($item.PSIsContainer -or $item.Length -eq 0 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Invalid Browser Source binary: $src"
    }
    $signature = Get-AuthenticodeSignature -LiteralPath $src
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'TikTok Pte\. Ltd\.|ByteDance') {
        throw "Untrusted Browser Source binary: $src"
    }
    $BrowserHashes[$rel] = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
}

$RuntimeDir = Join-Path $ProjectRoot ".runtime"
New-Item -ItemType Directory -Force -Path $RuntimeDir | Out-Null

$MarkerPath = Join-Path $RuntimeDir ".staged_source.json"
$NeedsCleanRefresh = [bool]$ForceRestage
if (-not $NeedsCleanRefresh -and (Test-Path $MarkerPath)) {
    try {
        $prev = Get-Content -Raw -Encoding UTF8 $MarkerPath | ConvertFrom-Json
        if (-not [bool]$prev.standalone -or
            [string]$prev.version -ne $DetectedVersion -or
            -not [string]::Equals([string]$prev.sourceDir, $SourceDir, [System.StringComparison]::OrdinalIgnoreCase)) {
            $NeedsCleanRefresh = $true
        }
    } catch {
        $NeedsCleanRefresh = $true
    }
} elseif (-not (Test-Path $MarkerPath)) {
    $NeedsCleanRefresh = $true
}

# Stage top-level core runtime files via bloat blocklist so minor TikTok updates that add
# new required runtime DLLs work automatically while Lynx, updaters, crash reporters,
# uninstallers, and Chromium license HTML remain excluded.
$ExcludedTopLevelExact = @(
    "lynx.dll",
    "lynx_core.js",
    "app_shell_updater.exe",
    "dump_reporter.exe",
    "elevation_service.exe",
    "parfait_crash_handler.exe",
    "tt_crash_reporter.exe",
    "tt_crash_reporter_config.dat",
    "tiktok live studio uninstaller.exe",
    "tiktok live studio launcher.backup",
    "licenses.chromium.html",
    "open source notice",
    "md5.json",
    "graph.json",
    "startup.zip",
    "ttnet.json"
)
$ExcludedTopLevelExt = @(".pdb", ".log", ".backup", ".zip", ".html", ".txt")

foreach ($f in (Get-ChildItem -Path $SourceDir -File)) {
    $lower = $f.Name.ToLowerInvariant()
    if ($ExcludedTopLevelExact -contains $lower) { continue }
    if ($lower.StartsWith("license.")) { continue }
    if ($ExcludedTopLevelExt -contains $f.Extension.ToLowerInvariant()) { continue }
    $dst = Join-Path $RuntimeDir $f.Name
    if ($NeedsCleanRefresh -or -not (Test-Path $dst)) {
        Copy-Item -Path $f.FullName -Destination $dst -Force
    }
}

# Copy ttnet.json separately so runtime never mutates SourceDir\ttnet.json even if ttnet writes persistParams
$TtnetSrc = Join-Path $SourceDir "ttnet.json"
if (Test-Path $TtnetSrc) {
    Copy-Item -Path $TtnetSrc -Destination (Join-Path $RuntimeDir "ttnet.json") -Force
}

# Minimal Chromium locale pak (en-US.pak only, skipping unused locales)
$LocalesDir = Join-Path $RuntimeDir "locales"
New-Item -ItemType Directory -Force -Path $LocalesDir | Out-Null
$enPakSrc = Join-Path $SourceDir "locales\en-US.pak"
$enPakDst = Join-Path $LocalesDir "en-US.pak"
if ((Test-Path $enPakSrc) -and ($NeedsCleanRefresh -or -not (Test-Path $enPakDst))) {
    Copy-Item -Path $enPakSrc -Destination $enPakDst -Force
}

# Full standalone copy for data\ (0.7 MB) so original TikTok LIVE Studio can be uninstalled
Copy-DirStandalone (Join-Path $SourceDir "data") (Join-Path $RuntimeDir "data") $NeedsCleanRefresh

# Stage headless resources\app\ (0 BrowserWindows, 0 static/, 0 aisdk/, 0 plugins/)
$AppDst = Join-Path $RuntimeDir "resources\app"
New-Item -ItemType Directory -Force -Path $AppDst, (Join-Path $AppDst "proto"), (Join-Path $AppDst "electron") | Out-Null

$RuntimePkg = @{
    name = "TikTok LIVE Studio"
    version = $DetectedVersion
    private = $true
    main = "bridge.js"
} | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText((Join-Path $AppDst "package.json"), $RuntimePkg)

Copy-Item -Path (Join-Path $ProjectRoot "bridge\app\bridge.js") -Destination (Join-Path $AppDst "bridge.js") -Force
Copy-Item -Path (Join-Path $ProjectRoot "bridge\app\protocol_core.js") -Destination (Join-Path $AppDst "protocol_core.js") -Force
Copy-Item -Path (Join-Path $ProjectRoot "bridge\app\browser_source_preload.js") -Destination (Join-Path $AppDst "browser_source_preload.js") -Force
foreach ($sub in @("rpc", "protocol", "runtime")) {
    $SubSrc = Join-Path $ProjectRoot "bridge\app\$sub"
    if (Test-Path $SubSrc) {
        Copy-DirStandalone $SubSrc (Join-Path $AppDst $sub) $true
    }
}

$IconSrc = Join-Path $ProjectRoot "assets\tiktok-rust-lite.ico"
$AssetsDst = Join-Path $AppDst "assets"
if (Test-Path $IconSrc) {
    New-Item -ItemType Directory -Force -Path $AssetsDst | Out-Null
    Copy-Item -Path $IconSrc -Destination (Join-Path $AssetsDst "icon.ico") -Force
}
$SoundSrcDir = Join-Path $SourceDir "resources\app\static\sound"
$SoundDstDir = Join-Path $AppDst "static\sound"
foreach ($snd in @("coins.wav", "ding.wav")) {
    $sp = Join-Path $SoundSrcDir $snd
    if (Test-Path $sp) {
        New-Item -ItemType Directory -Force -Path $SoundDstDir | Out-Null
        Copy-Item -Path $sp -Destination (Join-Path $SoundDstDir $snd) -Force
    }
}

# Extract MediaSDK Protobuf schema dynamically from the detected version's main-bundle.js
$ProtoSrc = Join-Path $AppDst "proto\mediasdk_proto.json"
$ExtractorJs = Join-Path $ProjectRoot "scripts\extract_mediasdk_proto.js"
$MainBundle = Join-Path $SourceDir "resources\app\electron\main-bundle.js"
$prevRunAsNode = $env:ELECTRON_RUN_AS_NODE
$prevCompat = $env:__COMPAT_LAYER
$prevPath = $env:PATH
try {
    $env:ELECTRON_RUN_AS_NODE = "1"
    $env:__COMPAT_LAYER = "RunAsInvoker"
    $env:PATH = "$SourceDir;$env:PATH"
    # The GUI-subsystem executable must finish before we use the schema.
    $extProc = Start-Process -FilePath (Join-Path $RuntimeDir "TikTok LIVE Studio.exe") `
        -ArgumentList @("`"$ExtractorJs`"", "`"$MainBundle`"", "`"$ProtoSrc`"") `
        -NoNewWindow -Wait -PassThru
    $extCode = $extProc.ExitCode
} finally {
    if ($null -eq $prevRunAsNode) { Remove-Item Env:\ELECTRON_RUN_AS_NODE -ErrorAction SilentlyContinue } else { $env:ELECTRON_RUN_AS_NODE = $prevRunAsNode }
    if ($null -eq $prevCompat) { Remove-Item Env:\__COMPAT_LAYER -ErrorAction SilentlyContinue } else { $env:__COMPAT_LAYER = $prevCompat }
    $env:PATH = $prevPath
}
if ($extCode -ne 0 -or -not (Test-Path $ProtoSrc)) {
    throw "Failed to extract MediaSDK Protobuf schema from $MainBundle (exit=$extCode)"
}

$NodeModulesDst = Join-Path $AppDst "node_modules"
$ProtobufPkgDst = Join-Path $NodeModulesDst "protobufjs\package.json"
if (-not (Test-Path $ProtobufPkgDst)) {
    if (Test-Path $NodeModulesDst) {
        Remove-Item -Recurse -Force $NodeModulesDst
    }
    Copy-Item -Recurse -Force -Path (Join-Path $ProjectRoot "bridge\app\node_modules") -Destination $NodeModulesDst
}

# DirectShow requires the universal visual filter and its libeffect runtime even for raw camera frames.
# Also isolates MediaSDK_V2\plugins\game_detour.dat inside .runtime so SourceDir receives zero writes.
$SdkSrcLib = Join-Path $SourceDir "resources\app\electron\sdk\lib"
$SdkDstRoot = Join-Path $AppDst "electron\sdk"
Remove-JunctionSafe $SdkDstRoot

$SdkDstLib = Join-Path $SdkDstRoot "lib"
$V2Src = Join-Path $SdkSrcLib "MediaSDK_V2"
$V2Dst = Join-Path $SdkDstLib "MediaSDK_V2"
$PluginsDst = Join-Path $V2Dst "plugins"
New-Item -ItemType Directory -Force -Path $SdkDstLib, $V2Dst, $PluginsDst | Out-Null

foreach ($f in (Get-ChildItem $SdkSrcLib -File)) {
    $dst = Join-Path $SdkDstLib $f.Name
    if ($NeedsCleanRefresh -or -not (Test-Path $dst)) {
        Copy-Item -Path $f.FullName -Destination $dst -Force
    }
}

foreach ($sub in @("ttlh_module", "camera")) {
    Copy-DirStandalone (Join-Path $SdkSrcLib $sub) (Join-Path $SdkDstLib $sub) $NeedsCleanRefresh
}

foreach ($f in (Get-ChildItem $V2Src -File)) {
    $dst = Join-Path $V2Dst $f.Name
    if ($NeedsCleanRefresh -or -not (Test-Path $dst)) {
        Copy-Item -Path $f.FullName -Destination $dst -Force
    }
}

Copy-DirStandalone (Join-Path $V2Src "RTCSDK_RES") (Join-Path $V2Dst "RTCSDK_RES") $NeedsCleanRefresh
Copy-DirStandalone (Join-Path $V2Src "libeffect") (Join-Path $V2Dst "libeffect") $NeedsCleanRefresh

$ExcludedPlugins = @(
    "effect_universal_canvas_filter.dll",
    "graffiti_visual_source.dll"
)
foreach ($f in (Get-ChildItem (Join-Path $V2Src "plugins") -File)) {
    if ($ExcludedPlugins -contains $f.Name) { continue }
    $dst = Join-Path $PluginsDst $f.Name
    if ($NeedsCleanRefresh -or -not (Test-Path $dst)) {
        Copy-Item -Path $f.FullName -Destination $dst -Force
    }
}

foreach ($rel in $BrowserFiles) {
    $dst = Join-Path $RuntimeDir $rel
    $item = Get-Item -LiteralPath $dst
    if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash -ne $BrowserHashes[$rel]) {
        throw "Browser Source verification failed: $dst"
    }
}

# Record staged source directory, version, and standalone flag
$MarkerObj = [ordered]@{
    sourceDir  = $SourceDir
    version    = $DetectedVersion
    standalone = $true
    stagedAt   = (Get-Date).ToString("o")
} | ConvertTo-Json -Depth 3
[IO.File]::WriteAllText($MarkerPath, $MarkerObj)

# Create a console-free Windows launcher shortcut using the local standalone icon
try {
    $TargetExe = Join-Path $ProjectRoot "tiktok-rust-lite.exe"
    if (-not (Test-Path $TargetExe)) {
        $TargetExe = Join-Path $ProjectRoot "target\release\tiktok-rust-lite.exe"
    }
    if (Test-Path $TargetExe) {
        $Wsh = New-Object -ComObject WScript.Shell
        $LegacyTarget = Join-Path $ProjectRoot "tiktok-studio-lite.exe"
        foreach ($LegacyName in @("TikTok Studio Lite.lnk", "TikTok LIVE Studio Lite.lnk")) {
            $LegacyPath = Join-Path $ProjectRoot $LegacyName
            if (Test-Path -LiteralPath $LegacyPath) {
                $LegacyLink = $Wsh.CreateShortcut($LegacyPath)
                if ($LegacyLink.TargetPath -eq $LegacyTarget -or $LegacyLink.TargetPath -eq $TargetExe) {
                    Remove-Item -LiteralPath $LegacyPath -Force
                }
            }
        }
        $Lnk = $Wsh.CreateShortcut((Join-Path $ProjectRoot "TikTok Rust Lite.lnk"))
        $Lnk.TargetPath = $TargetExe
        $Lnk.WorkingDirectory = $ProjectRoot
        $LocalIcon = Join-Path $ProjectRoot "assets\tiktok-rust-lite.ico"
        if (Test-Path $LocalIcon) {
            $Lnk.IconLocation = "$LocalIcon,0"
        } elseif (Test-Path $IconSrc) {
            $Lnk.IconLocation = "$IconSrc,0"
        }
        $Lnk.Save()
    }
} catch {
    # Non-fatal if WScript.Shell is unavailable
}

Write-Output "STAGED_OK: $RuntimeDir (standalone version $DetectedVersion from $SourceDir)"
