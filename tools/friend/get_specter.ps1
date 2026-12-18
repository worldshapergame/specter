# Puts the newest Specter for Garry's Mod into this computer's Garry's Mod: Specter itself (replacing any Specter that is
# there, which is kept aside), the Specter showcase map, Specter glass with its time of day, and Specter together.
# "Get Specter.bat" runs this. Nothing else of the game is changed.
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$Repo = "worldshapergame/specter"
$Asset = "specter-gmod.zip"

function Say($text) { Write-Host $text }
function Stop-Here($text) {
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

Say "Specter for Garry's Mod"
Say ""

$game = Find-GarrysMod
if (-not $game) {
    $game = Read-Host "Garry's Mod was not found. Paste its folder (the one with garrysmod in it)"
    $game = $game.Trim('"', ' ')
    if (-not (Test-Path (Join-Path $game "garrysmod"))) { Stop-Here "There is no garrysmod folder in $game." }
}
Say "Garry's Mod: $game"

$bin = Join-Path $game "bin\win64"
if (-not (Test-Path (Join-Path $bin "gmod.exe"))) {
    Stop-Here ("Specter needs the 64-bit Garry's Mod. In Steam: right-click Garry's Mod, Properties, Betas, choose " +
        "'x86-64 - Chromium + 64-bit binaries', let it update, then run this again.")
}

while (Get-Process -Name gmod, hl2 -ErrorAction SilentlyContinue) {
    Read-Host "Garry's Mod is running. Close it, then press Enter"
}

# The newest release that has the package (a test release too)
Say "Looking for the newest Specter..."
$headers = @{ "User-Agent" = "specter-installer"; "Accept" = "application/vnd.github+json" }
try {
    $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases?per_page=20" -Headers $headers
} catch {
    Stop-Here "GitHub could not be reached: $($_.Exception.Message)"
}
$release = $null
$url = $null
foreach ($r in $releases) {
    $found = $r.assets | Where-Object { $_.name -eq $Asset } | Select-Object -First 1
    if ($found) { $release = $r; $url = $found.browser_download_url; $size = $found.size; break }
}
if (-not $url) { Stop-Here "No Specter release with $Asset is out yet." }
Say ("Specter {0}, {1:N0} MB" -f $release.tag_name, ($size / 1MB))

$temp = Join-Path $env:TEMP ("specter-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    $zip = Join-Path $temp $Asset
    Say "Downloading..."
    $ProgressPreference = "SilentlyContinue"
    Invoke-WebRequest -Uri $url -OutFile $zip -Headers @{ "User-Agent" = "specter-installer" } -UseBasicParsing
    $ProgressPreference = "Continue"
    $unpacked = Join-Path $temp "unpacked"
    Expand-Archive -Path $zip -DestinationPath $unpacked
    foreach ($needed in "bin\win64\d3d9.dll", "bin\win64\specter_dxvk.dll", "garrysmod\maps\specter_showcase.bsp") {
        if (-not (Test-Path (Join-Path $unpacked $needed))) { Stop-Here "The download is not whole ($needed is missing)." }
    }

    # Specter: the Specter that is there now is kept aside, then replaced
    $stamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $aside = Join-Path $bin "specter_before_$stamp"
    foreach ($name in "d3d9.dll", "specter_dxvk.dll", "specter_net.bin") {
        $there = Join-Path $bin $name
        if (Test-Path $there) {
            if (-not (Test-Path $aside)) { New-Item -ItemType Directory -Path $aside | Out-Null }
            Copy-Item $there (Join-Path $aside $name)
        }
    }
    foreach ($file in Get-ChildItem (Join-Path $unpacked "bin\win64") -File) {
        Copy-Item $file.FullName (Join-Path $bin $file.Name) -Force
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

    # A shortcut that starts the game as Specter is meant to be played (with -insecure: it stays off VAC servers)
    $desktop = [Environment]::GetFolderPath("Desktop")
    $shortcut = Join-Path $desktop "Garry's Mod with Specter.url"
    [IO.File]::WriteAllText($shortcut, "[InternetShortcut]`r`nURL=steam://run/4000//-insecure/`r`n")

    Say ""
    Write-Host "Done: Specter $($release.tag_name), the showcase map, Specter glass and Specter together." -ForegroundColor Green
    if (Test-Path $aside) { Say "The Specter that was there before is kept in $aside" }
    if (-not (Test-Path (Join-Path $bin "nvngx_dlssd.dll"))) {
        Say "(Without NVIDIA's nvngx_dlssd.dll in $bin the picture is not cleaned by Ray Reconstruction.)"
    }
    Say "Start the game with the 'Garry's Mod with Specter' shortcut on the desktop."
} finally {
    Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue
}
Read-Host "Press Enter to close"
