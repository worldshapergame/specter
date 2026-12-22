# Specter

**[Download Specter 0.1.9](https://github.com/worldshapergame/specter/releases/tag/v0.1.9)** for 64-bit Garry's Mod. [Windows installer](https://github.com/worldshapergame/specter/releases/latest/download/Get.Specter.bat) · [Linux and Proton](https://github.com/worldshapergame/specter/releases/latest/download/get_specter.sh) · [Changes and setup](releases/v0.1.9.md)

The [v0.1.9 tag](https://github.com/worldshapergame/specter/tree/v0.1.9) includes the renderer, settings, sound and showcase map sources. For the original packaging snapshot, download [specter-source-v0.1.9.zip](https://github.com/worldshapergame/specter/releases/download/v0.1.9/specter-source-v0.1.9.zip) or run `python releases/get_source.py` from a clone to verify and unpack it.

Specter replaces the light and sound of 3D games with a physical simulation, in real time: light traced by wavelength
instead of red, green and blue, materials recognised from how they look and behave, and sound traced through the same
scene. Garry's Mod comes first. The engine knows nothing about any one game, so others can follow.

See [For a friend](#for-a-friend) for automatic updates.

| Step | What | State |
|---|---|---|
| 1 | Specter's `d3d9.dll` runs the game on Vulkan with ray tracing switched on | done |
| 2 | The game's scene in the ray tracer: map, props, characters, effects, mirrors, water | done |
| 3 | Wavelength path tracing with the map's sun and lamps, and DLSS Ray Reconstruction | done |
| 4 | Materials and surface depth from plain game textures | under way: metals by wavelength, bumps and shine from the game's own pictures, real depth where those have bumps, and textures drawn four times finer |
| 5 | Refraction, colour splitting, caustics, thin films, fog, and simulations of its own for water and other fluids, smoke and fire | |
| 6 | [Traced sound](crates/specter-audio/README.md) | Windows Play testbed. Propagation, solids, diffraction, room reflections, water and binaural playback |
| 7 | Frame generation, AMD cards, Linux | under way: frame cap and vertical sync, Specter's own late warp and frames between, NVIDIA DLSS and AMD FSR Frame Generation; AMD cards and Linux not yet tried |
| 8 | Launcher and first release | |
| 9 | Other games: Direct3D 11, then 12, Vulkan and OpenGL | |

## Traced sound

The Windows x64 Play build traces individual sounds from the client and the local singleplayer server. It also processes the game's Windows audio output in place. UI, voice, music, streamed audio and remote server sounds can pick up the listener's room even when the game never supplies their separate positions. Only individual sources can be traced through intervening walls or assigned their own travel time.

Open **Sound** in the numpad 8 menu to adjust level, echoes, diffraction, headphone processing or the path update rate. Turn **Traced sound** off to bypass both paths. See the [audio guide](crates/specter-audio/README.md) for installation and coverage limits, and the [Play measurements](crates/specter-audio/README.md#windows-and-positional-capture-checks) for routing and performance.

The [sound gallery](crates/specter-audio/README.md#sound-gallery) is on `specter_showcase`. Walk right past the time controls, then follow the brick path through two speaker arches behind the original hall. The new courtyard has two listening rooms, two test walls, a sliding door, a steel disc, a moving speaker and a pool.

## Showcase tour

Load **specter_showcase** and look just left of spawn for sign 00. Follow signs 00–103 from the glass, light and water exhibits through the sound courtyard, Lantern Quay and the Paint Yard. The [walking guide](tools/maps/README.md) lists the stops and how to rebuild the map.

See [reflections and the optical tour](crates/specter-render/OPTICS.md) for the local sun buttons, `time day`, `time night full` and world-space sun shadows under **Light → Screen space**.

## How it gets into a game

```
game -> Specter's d3d9.dll -> DXVK (Direct3D 9 on Vulkan) -> Specter's Vulkan seam -> graphics card
```

What the game draws is read from its own shader code, not from names: which constants place things in the world, which
colour them, and which texture lies over which. Where Specter knows a game, as it does Garry's Mod, it also takes the
map from the game's files, so that what is out of view still throws light and shadow.

No game file is changed. Specter's DLLs sit next to the game's program and are found before the system's.

**Multiplayer:** Specter is for singleplayer and for playing with friends. It puts its own code in the game, so it is
meant to be used with Garry's Mod started with `-insecure`, which keeps it off servers that use VAC. It does not hide
from anti-cheat, and will not.

**Light levels:** games show a lamp and the sun nearly equally bright. Specter gives them the strengths they have outside:
about 100,000 lux in the sun, a few hundred under a lamp, a screen of 500 candelas per square meter. An eye then gets
used to each place as yours would. `SPECTER_LEVELS=game` keeps the game's own balance instead. Where no light gets to it
is black, either way.

**Your screen:** Specter reads how your screen shows colours, from the colour profile Windows keeps for it, else from what
the screen says of itself (as Windows' own colour management does), else taking it to be an sRGB screen at gamma 2.2;
the log says which. It gives each pixel the codes that make your screen give that light, with no banding in dark
gradients, and shows a colour more intense than your screen can as the nearest it can that looks as light and of the
same hue. `SPECTER_DISPLAY` can name `gamma2.2`, `piecewise` (the sRGB curve, as before) or a profile's path instead.

## Exporting logs

Open Specter with numpad 8 and press **Export logs** in the header. The Desktop gets a new
`Specter logs <date and time>` folder with this session's `specter.log`. Review it before sharing
(it may contain local paths). Nothing is uploaded.

Logging starts when the game loads the DLL. A panic or abnormal exit saves a **Specter crash** folder
with the log and `crash.txt`, even before the menu opens. If the game stops before the watcher starts,
or the Desktop is unavailable, the next start retries from `specter-sessions` beside the DLL.
The Proton updater passes the Linux Desktop through `SPECTER_DESKTOP` (an absolute Windows path).

## Filling screen-space reflections

Open **Numpad 8 > Light**. **Cubemap fill** defaults to on when **Screen-space reflections** is enabled. Missing reflected views use the game's own baked textures when available. Moving objects outside the screen still need world reflections. See [settings](crates/specter-settings/README.md#cubemap-fill) and the [floor and glass comparisons](crates/specter-render/OPTICS.md#filling-screen-space-reflections).

## Frames

**Measured on the RTX 5060 Ti.** On the 1366 x 768 showcase route with screen-space paths and reflections, RR and two neural passes, the installed build measured **33.53 FPS / 26.14 low** at native and **70.05 / 38.47** on Fast. Each figure pools three uncapped launches, with generation and warp off. Native uses **as set**, traced size 1 and neural resolution 100%. The helper pads the outer tile and crops it after inference. Fast retains its smaller internal grids. Both modes still miss a steady 60 FPS. See the [render timings](crates/specter-render/OPTICS.md#native-neural-path-and-frame-pacing).

Specter shows the game's frames itself. By default it shows no more frames a second than the screen does, each waiting
for the screen (vertical sync); both are in the menu's "Frames" section (`SPECTER_VSYNC=off`, `SPECTER_FRAMECAP=off`,
`SPECTER_CAP_RATE` for a cap of your own). The frame cap paces the game with NVIDIA Reflex where the card has it, AMD
Anti-Lag 2 where that is there, and Specter's own timer elsewhere.

- **Frame warp** (`SPECTER_WARP=on`): just before a frame is shown it is turned to where the mouse points then, so turning
  answers at the rate frames are shown. Things held in the hands and the game's panels stay put.
- **Frame generation** (`SPECTER_FRAMEGEN`: auto, off, 2x, 3x, 4x): frames made between the game's own. Auto makes only
  as many as reach the cap, none while the game does by itself. `SPECTER_FRAMEGEN_BY` says who makes them:
  - NVIDIA DLSS Frame Generation on RTX 40 and 50 cards (up to 3 between on RTX 50), with `nvngx_dlssg.dll` beside
    Specter;
  - AMD FSR Frame Generation on any card, FSR 4's on the AMD cards that have it, with AMD's
    `amd_fidelityfx_loader_vk.dll` and `amd_fidelityfx_framegeneration_vk.dll` beside Specter;
  - Specter's own, on any card, with nothing else: it carries the newest frame on along how things move, so it adds no
    delay, but it cannot know what comes into view.

  DLSS and FSR make each frame from the game's last two, so they show moments up to a frame past; the warp then turns
  each to the newest mouse input, so turning still answers at once. The menu says who makes them, and why not another.
- **Motion blur** (`SPECTER_BLUR`, in the menu's "Eye" section): an eye or a camera gathers light over a stretch of
  time, and each point blurs along the path it really took meanwhile: turning things in arcs, a bright lamp into a
  trail that holds all its light. Seen by an eye (`SPECTER_VIEWER`, the usual), that time follows the light, from about
  0.1 s in the dark to 0.025 s in daylight (Bloch's law), less what your own eye adds looking at the screen and never
  less than a frame; the eye holds still on what is in the middle of the screen, so turning alone does not blur.
  `SPECTER_VIEWER=camera` chooses shutter and ISO as an automatic camera at f/2.8 does, and blurs its own turning too.

**AMD cards and Linux:** everything Specter does runs on Vulkan, so it needs no NVIDIA part. Without NVIDIA's NGX there
is no Ray Reconstruction, as in a build without its SDK, and frames between are made by FSR or Specter's own. On Linux,
Garry's Mod runs in Proton: put Specter's DLLs beside the game's program as on Windows and start it with
`WINEDLLOVERRIDES="d3d9=n,b" %command%` in its launch options. NVIDIA's DLSS under Proton also needs
`PROTON_ENABLE_NVAPI=1`. Neither has been tried yet.

## Building

Windows, with Rust, Python, Git, the Vulkan SDK and a 64-bit MinGW-w64 GCC on the path:

```sh
git clone --recursive https://github.com/worldshapergame/specter
cd specter
pip install meson ninja
bash tools/build_dxvk.sh
cargo build --release
```

`target/release/d3d9.dll` and `build/dxvk/specter_dxvk.dll` belong side by side.
Include `target/release/specter-watch.exe` beside them for immediate crash reports.

For DLSS Ray Reconstruction, get [NVIDIA's DLSS SDK](https://github.com/NVIDIA/DLSS), name its folder in
`SPECTER_DLSS_SDK` before `cargo build`, and put its `nvngx_dlssd.dll` beside the two DLLs. The SDK has NVIDIA's own
licence and is not part of this repository. Without it everything still builds, and the picture stays uncleaned. Its
`nvngx_dlssg.dll` beside them gives DLSS Frame Generation.

For AMD FSR Frame Generation, get [AMD's FidelityFX SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK)
(2.x), name its folder in `SPECTER_FSR_SDK` before `cargo build`, and put `amd_fidelityfx_loader_vk.dll` and
`amd_fidelityfx_framegeneration_vk.dll` from its `Kits/FidelityFX/signedbin` beside the DLLs, or name that folder in
`SPECTER_FSR`. Only its headers are built in.

For Anorix, a runtime of its own that is not in this repository, put its folder as `anorix` beside the two DLLs (a
release may carry it). Without it Specter builds and runs all the same. Use **Numpad 8 > Neural renderer > Passes**
for **0 to 16** whole passes. The default is **2**. Zero bypasses the network. The on/off switch
keeps the count. Ray Reconstruction runs once before the stack when enabled. Without it, Specter
uses its temporal cleaner at native resolution. Each additional pass reuses the same network and
the previous output. The launch options are `SPECTER_ANORIX`, `SPECTER_ANORIX_STACK` and
`SPECTER_ANORIX_MODE` (preset 1 to 8). See the [settings guide](crates/specter-settings/README.md)
and [GMod measurements](crates/specter-render/OPTICS.md#native-neural-path-and-frame-pacing).

Two switches in the menu's Picture section are for seeing the light plainly: `SPECTER_TONEMAP=off` shows it only as bright as the
exposure says, not as it looks to an eye (what is brighter than the screen is cut off), and `SPECTER_LUT=off` leaves out the
tables that fit colours to the screen. Both are on by themselves.

`target/release/d3d9_probe <d3d9.dll> <out.bmp>` draws a few frames through any `d3d9.dll` without a game, which is the
quickest check that a build works.

`target/release/still <game folder> gm_construct tools/testbed/gm_construct.json <out folder>` draws places of a map
through Specter's ray tracer, also without the game.

`target/release/proof` measures the light in scenes whose answer is known, such as a white room that has to come out at
exactly 1 and a sealed one that has to stay black. With `SPECTER_LIGHT=truth` that, `still` and the game itself show the
slow reference, which keeps and guesses nothing; `tools/testbed/same_light.py` compares the two.

`tools/testbed/tour.py <name>` runs a separate copy of Garry's Mod in `testbed/` through the same places, and keeps
pictures and frame times in `runs/<name>`. With `SPECTER_GAME=none` Specter plays the stranger there: it uses nothing it
knows of Garry's Mod, which is how other games will look to it. The goal is 100 frames a second at 1366x768 traced at
full size, with the slowest 1% of frames within 12.5 ms, on a GeForce RTX 5060 Ti without frame generation.

Several tours can run at once: each takes a lane of its own (`tools/testbed/lanes.py`), a copy of the test game whose
read-only files are hard links to the first one's. `tour.py --timed`, or `lanes.py run --timed -- COMMAND`, waits until
it has the card to itself and holds the others back meanwhile, so that its frame times compare.

`tools/live/game.py start` keeps one such game running while Specter changes: `tools/live/shaders.py` compiles each
shader you save and the game makes it into a new kernel before its next frame, `tools/live/set.py NAME=value` retunes
it, and `game.py say`, `shot` and `log` talk to it. A shader that does not compile leaves the game as it was. Changes to
Rust code, or to the structs it shares with the shaders, still need a new build and game.

Garry's Mod can draw on a thread of its own, which is up to a third faster with Specter on places with much to draw.
It is off in the game as it comes: start it with
`+gmod_mcore_test 1 +mat_queue_mode 2 +cl_threaded_bone_setup 1`, or put that after `--` for `tour.py`.

## Garry's Mod add-ons

`python tools/gmod/install.py <game folder>` puts two add-ons into a Garry's Mod. Neither needs Specter, and Specter
needs neither.

- **Specter glass:** prisms, lenses, balls, slabs and rods of real kinds of glass and gems, smooth, to spawn, carry with
  the physics gun and change (hold C, right-click one). Bullets split the glass into smaller pieces for up to three
  generations. Older objects stop moving when 48 bodies are active. Pick them up with the physics gun to move them
  again. Up to 96 shards last for a minute, with at most 12 new pieces per simulation tick.
  Set the clock in Utilities > Specter > Time of day or use `time sunrise`, `time sunset`, `time 18:30`,
  `time midnight full`, `time evening new` or `time noon full`. The chosen phase stays in effect until changed.
  Phases are `new`, `crescent`, `first`, `gibbous`, `full`, `waninggibbous`, `last` and `waningcrescent`.
  Use `time pause`, `time resume` or `day_minutes 10` to control the clock. The longer commands `specter_time` and
  `specter_day_minutes` still work. Maps can use a `specter_daytime` entity with `SetTime evening` or `SetMinutes 10`.
- **Specter together:** for playing with friends in your game. The server sends a friend the world every tick and shows
  it to them two ticks late instead of 100 ms; the map and the Lua go over at 256 KB a second or more; of your Workshop
  add-ons a friend gets only those whose models or materials are in the world: before they come in, and the rest as
  they are spawned. Q menu, Utilities, Specter, Together.

### For a friend

Specter keeps itself up to date: each start of the game takes the newest release first.

- Windows: `tools/friend/Get Specter.bat` (also on each release) gets the newest release's `specter-gmod.zip` and puts
  Specter, the showcase map and both add-ons into their Garry's Mod, keeping any Specter that was there aside. Then
  the *Garry's Mod with Specter* shortcut on the desktop starts the game, after taking any newer Specter.
- Linux, through Proton (the game's 64-bit Windows build; Compatibility: Proton Experimental, Betas: x86-64):
  `curl -fsSL https://github.com/worldshapergame/specter/releases/latest/download/get_specter.sh | bash`
  does the same with `specter-gmod.tar.gz`, then says what to put in the game's launch options once
  (`".../bin/win64/specter_update.sh" %command%`).

`tools/friend/package.py` makes both packages; `tools/friend/release.py` puts them out as a new test release.

## Layout

| Path | Holds |
|---|---|
| `crates/specter-core` | What every part shares |
| `crates/specter-vk` | The Vulkan seam: adds ray tracing to the game's device |
| `crates/capture-d3d9` | The `d3d9.dll` a Direct3D 9 game loads |
| `crates/specter-render`, `shaders` | The Vulkan renderer and its Slang kernels |
| `crates/specter-vendor` | The seam to NVIDIA's DLSS SDK, empty when built without it |
| `crates/game-gmod` | Garry's Mod's archives, maps, textures, materials and models |
| `crates/specter-testbed` | Tests that need a graphics card but no game |
| `third_party/dxvk`, `patches/dxvk` | DXVK, unmodified, and Specter's patches to it |
| `tools` | Build and test scripts |

## Licence

Specter is [MIT](LICENSE). What it builds on is listed in [THIRD-PARTY.md](THIRD-PARTY.md). Specter is not affiliated
with Valve, Facepunch Studios, NVIDIA or AMD.
