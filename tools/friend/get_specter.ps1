# Puts the newest Specter for Garry's Mod into this computer's Garry's Mod: Specter itself (replacing any Specter that is
# there, which is kept aside), the Specter showcase map, Specter glass with its time of day, and Specter together.
# "Get Specter.bat" runs this. Nothing else of the game is changed.
#
# It also puts a copy of itself beside Specter (bin\win64\specter_update.ps1) and a shortcut on the desktop that runs
# that copy with -Play: then it only looks whether a newer Specter is out on GitHub, takes it if so, and starts the
# game. So Specter keeps itself up to date. Where GitHub cannot be reached, the game starts with the Specter it has.
param([switch]$Play)
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$Repo = "worldshapergame/specter"
$Asset = "specter-gmod.zip"
$Headers = @{ "User-Agent" = "specter-installer"; "Accept" = "application/vnd.github+json" }

$log = $null
function Say($text) {
    if ($Play) {
        if ($log) { Add-Content -Path $log -Value ("{0}  {1}" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"), $text) }
    } else {
        Write-Host $text
    }
}
# (SPECTER_UPDATE_TEST, a folder: a test of this, which starts no game and puts the shortcut there)
$Test = $env:SPECTER_UPDATE_TEST
function Start-Game {
    if ($Test) { Say "(the game would start now)"; return }
    # (with -insecure: it stays off VAC servers)
    Start-Process "steam://run/4000//-insecure/"
}
function Stop-Here($text) {
    if ($Play) {
        Say $text
        Start-Game
        exit 1
    }
    Write-Host ""
    Write-Host $text -ForegroundColor Red
    Write-Host ""
    Read-Host "Press Enter to close"
    exit 1
}

# Where Steam keeps Garry's Mod: Steam's own folder, and every library folder it lists
function Find-GarrysMod {
    $steams = @()
    foreach ($key in "HKCU:\Software\Valve\Steam", "HKLM:\SOFTWARE\WOW6432Node\Valve\Steam", "HKLM:\SOFTWARE\Valve\Steam") {
        $item = Get-ItemProperty $key -ErrorAction SilentlyContinue
        if ($item.SteamPath) { $steams += $item.SteamPath }
        if ($item.InstallPath) { $steams += $item.InstallPath }
    }
    $libraries = @()
    foreach ($steam in $steams) {
        $steam = $steam -replace "/", "\"
        $libraries += $steam
        $vdf = Join-Path $steam "steamapps\libraryfolders.vdf"
        if (Test-Path $vdf) {
            foreach ($m in [regex]::Matches((Get-Content $vdf -Raw), '"path"\s+"([^"]+)"')) {
                $libraries += ($m.Groups[1].Value -replace "\\\\", "\")
            }
        }
    }
    foreach ($library in ($libraries | Select-Object -Unique)) {
        $game = Join-Path $library "steamapps\common\GarrysMod"
        if (Test-Path (Join-Path $game "garrysmod")) { return $game }
    }
    return $null
}

# The game: where this copy lies (bin\win64 of it), or where Steam has it
$game = $null
if ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot "..\..\garrysmod"))) {
    $game = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
}
if (-not $game) { $game = Find-GarrysMod }
$bin = if ($game) { Join-Path $game "bin\win64" } else { $null }
if ($Play -and $bin -and (Test-Path $bin)) { $log = Join-Path $bin "specter_update.log" }

Say "Specter for Garry's Mod"
Say ""
if (-not $game) {
    if ($Play) { Stop-Here "Garry's Mod was not found." }
    $game = Read-Host "Garry's Mod was not found. Paste its folder (the one with garrysmod in it)"
    $game = $game.Trim('"', ' ')
    if (-not (Test-Path (Join-Path $game "garrysmod"))) { Stop-Here "There is no garrysmod folder in $game." }
    $bin = Join-Path $game "bin\win64"
}
Say "Garry's Mod: $game"

if (-not (Test-Path (Join-Path $bin "gmod.exe"))) {
    Stop-Here ("Specter needs the 64-bit Garry's Mod. In Steam: right-click Garry's Mod, Properties, Betas, choose " +
        "'x86-64 - Chromium + 64-bit binaries', let it update, then run this again.")
}

# (a game already running keeps the Specter it has)
if ($Play -and (Get-Process -Name gmod, hl2 -ErrorAction SilentlyContinue)) {
    Start-Game
    exit 0
}
while (Get-Process -Name gmod, hl2 -ErrorAction SilentlyContinue) {
    Read-Host "Garry's Mod is running. Close it, then press Enter"
}

# The newest release that has the package (a test release too)
Say "Looking for the newest Specter..."
try {
    $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases?per_page=20" -Headers $Headers -TimeoutSec 15
} catch {
    # Direct release downloads stay available when the public API is rate limited.
    try {
        $base = "https://github.com/$Repo/releases"
        $sums = (New-Object Net.WebClient).DownloadString("$base/latest/download/SHA256SUMS.txt")
        if ($sums -notmatch '(?m)^# Specter (v[0-9]+\.[0-9]+\.[0-9]+)\r?$') { throw "No release tag" }
        $tag = $Matches[1]
        $pattern = '(?m)^([a-f0-9]{64})  ' + [regex]::Escape($Asset) + '\r?$'
        if ($sums -notmatch $pattern) { throw "No package checksum" }
        $entry = @{name=$Asset; digest="sha256:$($Matches[1])"; browser_download_url="$base/download/$tag/$Asset"}
        $releases = @(@{tag_name=$tag; assets=@($entry)})
    } catch {
        Stop-Here "Could not read the Specter release or checksums. $($_.Exception.Message)"
    }
}
$release = $null
$found = $null
foreach ($r in $releases) {
    $found = $r.assets | Where-Object { $_.name -eq $Asset } | Select-Object -First 1
    if ($found) { $release = $r; break }
}
if (-not $found) { Stop-Here "No Specter release with $Asset is out yet." }
# (which release and which upload of its package: a package put up again is new too)
$revision = if ($found.digest) { $found.digest } else { $found.id }
$version = "{0} {1}" -f $release.tag_name, $revision
$versionFile = Join-Path $bin "specter_version.txt"
$had = if (Test-Path $versionFile) { (Get-Content $versionFile -Raw).Trim() } else { "" }
if ($Play -and $had -eq $version) {
    Say "Specter $($release.tag_name) is the newest."
    Start-Game
    exit 0
}
Say "Specter $($release.tag_name)"

$temp = Join-Path $env:TEMP ("specter-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    $zip = Join-Path $temp $Asset
    Say "Downloading..."
    $ProgressPreference = "SilentlyContinue"
    Invoke-WebRequest -Uri $found.browser_download_url -OutFile $zip -Headers @{ "User-Agent" = "specter-installer" } -UseBasicParsing
    $ProgressPreference = "Continue"
    # (GitHub says what the upload's SHA-256 is; a download that differs is not used)
    if ($found.digest -and $found.digest -like "sha256:*") {
        $got = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
        if ("sha256:$got" -ne $found.digest.ToLower()) { Stop-Here "The download is not what GitHub says it is." }
    }
    $unpacked = Join-Path $temp "unpacked"
    Expand-Archive -Path $zip -DestinationPath $unpacked
    foreach ($needed in "bin\win64\d3d9.dll", "bin\win64\specter_dxvk.dll", "garrysmod\maps\specter_showcase.bsp") {
        if (-not (Test-Path (Join-Path $unpacked $needed))) { Stop-Here "The download is not whole ($needed is missing)." }
    }

    # Specter: the Specter that is there now is kept aside (the last two of those), then replaced
    $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $aside = Join-Path $bin "specter_before_$stamp"
    foreach ($name in "d3d9.dll", "specter_dxvk.dll", "specter_net.bin") {
        $there = Join-Path $bin $name
        if (Test-Path $there) {
            if (-not (Test-Path $aside)) { New-Item -ItemType Directory -Path $aside | Out-Null }
            Copy-Item $there (Join-Path $aside $name)
        }
    }
    Get-ChildItem $bin -Directory -Filter "specter_before_*" | Sort-Object Name -Descending | Select-Object -Skip 2 |
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($file in Get-ChildItem (Join-Path $unpacked "bin\win64") -File) {
        Copy-Item $file.FullName (Join-Path $bin $file.Name) -Force
    }

    # Anorix, when the package carries it: replaced whole. The presets that come with it only where there is none of that
    # name yet, so the player's own presets stay as they are.
    $anorix = Join-Path $unpacked "bin\win64\anorix"
    if (Test-Path $anorix) {
        $to = Join-Path $bin "anorix"
        if (Test-Path $to) { Remove-Item $to -Recurse -Force }
        Copy-Item $anorix $to -Recurse
    }
    $presets = Join-Path $unpacked "bin\win64\specter_presets"
    if (Test-Path $presets) {
        $to = Join-Path $bin "specter_presets"
        New-Item -ItemType Directory -Path $to -Force | Out-Null
        foreach ($file in Get-ChildItem $presets -File) {
            if (-not (Test-Path (Join-Path $to $file.Name))) { Copy-Item $file.FullName (Join-Path $to $file.Name) }
        }
    }

    # The recogniser of materials: Specter's settings beside it say where it lies (other settings stay as they are)
    $net = Join-Path $bin "specter_net.bin"
    if (Test-Path $net) {
        $settings = Join-Path $bin "specter_settings.txt"
        $lines = @()
        if (Test-Path $settings) { $lines = @(Get-Content $settings | Where-Object { $_ -notmatch '^\s*SPECTER_NET\s*=' }) }
        $lines += "SPECTER_NET=$net"
        [IO.File]::WriteAllText($settings, (($lines -join "`r`n") + "`r`n"), (New-Object Text.UTF8Encoding($false)))
    }

    # Install only the four files owned by the listener adapter.
    foreach ($rel in "bin\gmcl_specter_audio_win64.dll", "bin\gmsv_specter_audio_win64.dll",
                       "autorun\client\specter_audio.lua", "autorun\server\specter_audio.lua") {
        $src = Join-Path $unpacked "garrysmod\lua\$rel"
        if (Test-Path -LiteralPath $src -PathType Leaf) {
            $dst = Join-Path $game "garrysmod\lua\$rel"
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dst) | Out-Null
            Copy-Item -LiteralPath $src -Destination $dst -Force
        }
    }

    # The map
    $maps = Join-Path $game "garrysmod\maps"
    New-Item -ItemType Directory -Path $maps -Force | Out-Null
    Copy-Item (Join-Path $unpacked "garrysmod\maps\specter_showcase.bsp") (Join-Path $maps "specter_showcase.bsp") -Force

    # The add-ons: each of these folders is replaced whole, no other is touched
    $addons = Join-Path $game "garrysmod\addons"
    New-Item -ItemType Directory -Path $addons -Force | Out-Null
    foreach ($addon in "specter_glass", "specter_together") {
        $from = Join-Path $unpacked "garrysmod\addons\$addon"
        if (-not (Test-Path $from)) { continue }
        $to = Join-Path $addons $addon
        if (Test-Path $to) { Remove-Item $to -Recurse -Force }
        Copy-Item $from $to -Recurse
        Say "  add-on $addon"
    }

    # This, beside Specter, and a shortcut that runs it before the game starts: Specter stays up to date
    $updater = Join-Path $bin "specter_update.ps1"
    if ($PSCommandPath -and ($PSCommandPath -ne $updater) -and -not (Test-Path (Join-Path $unpacked "bin\win64\specter_update.ps1"))) {
        Copy-Item $PSCommandPath $updater -Force
    }
    $desktop = if ($Test) { $Test } else { [Environment]::GetFolderPath("Desktop") }
    if (Test-Path $updater) {
        Remove-Item (Join-Path $desktop "Garry's Mod with Specter.url") -ErrorAction SilentlyContinue
        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut((Join-Path $desktop "Garry's Mod with Specter.lnk"))
        $link.TargetPath = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
        $link.Arguments = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Minimized -File `"$updater`" -Play"
        $link.WorkingDirectory = $bin
        $link.IconLocation = (Join-Path $bin "gmod.exe") + ",0"
        $link.Description = "Garry's Mod with Specter, kept up to date"
        $link.Save()
    } else {
        # (a package from before Specter kept itself up to date)
        [IO.File]::WriteAllText((Join-Path $desktop "Garry's Mod with Specter.url"), "[InternetShortcut]`r`nURL=steam://run/4000//-insecure/`r`n")
    }
    [IO.File]::WriteAllText($versionFile, $version)

    Say ""
    if ($Play) {
        Say "Updated to Specter $($release.tag_name)."
    } else {
        Write-Host "Done: Specter $($release.tag_name), the showcase map, Specter glass and Specter together." -ForegroundColor Green
        if (Test-Path $aside) { Say "The Specter that was there before is kept in $aside" }
        if (-not (Test-Path (Join-Path $bin "nvngx_dlssd.dll"))) {
            Say "(Without NVIDIA's nvngx_dlssd.dll in $bin the picture is not cleaned by Ray Reconstruction.)"
        }
        Say "Start the game with the 'Garry's Mod with Specter' shortcut on the desktop: it gets each new Specter first."
    }
} finally {
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}
if ($Play) {
    Start-Game
} elseif (-not $Test) {
    Read-Host "Press Enter to close"
}
