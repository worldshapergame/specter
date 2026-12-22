# Reflections and the optical tour

## At the controls

On specter_showcase, use the red pushbuttons on the short white stands beside the exhibits. Look down at the cap from a step away and press Use. The same clock works from the console.

| Command | Result |
| --- | --- |
| `time day` | Hold the sun at the map designer's lighting direction. The showcase uses 45 degrees elevation, with the rays travelling at yaw 60 degrees. |
| `time night` | Hold at the end of evening twilight, when the sun first reaches 18 degrees below the horizon. |
| `time night full` or `time night new` | Use that same night threshold and change the moon. Omitting the phase keeps the current one. |
| `time resume` | Continue from the alignment at the existing pace. An ordinary time command also releases an automatic hold. An explicit pause stays paused. |

The full direction matters. The sun crosses the same height in the morning and afternoon, but only one crossing lines up with the roof aperture and the lens axes. Specter fits the daily arc to the map's light. In the showcase that gives approximately 13:30:29 for day and 19:35:10 for night. If a map has no usable design sun, daylight starts when the sky reaches its full-day colour at 30 degrees. Moonlight and lamps can still light a scene at night.

The 14 local controls serve the sample bench, colour bounce, both sun lenses, outdoor ball, filters, garden prism, cut gem, sun mirror, Newton's room, aquarium, pool, facing mirrors and stained glass. The existing time and phase panels remain by the spawn. The two-lamp room uses its own lights.

- In the southwest room look under the crown sphere at the top of the plinth. To its right, a vertical slit narrows the beam before it enters the upright glass prism. At the second face the light is close to the critical angle, so the colours spread across the east wall. Stand to the side of the beam.
- Enter the facing mirrors through the south opening. The two end mirrors return oblique rays. The roof and entrance are open, so a ray that exits through either opening can still see the outside.
- For a reflected sun patch, stand by the garden mirror and face away from it towards the stone floor. The full world mode keeps fixed reflectors in the scene even if the game stops drawing their camera pass.

## The Moon

The sky clock supplies two independent directions. A camera ray intersects a half-degree sphere at the lunar direction. The visible side uses the near-side [NASA LRO maps](assets/README.md) embedded in the DLL. The albedo is decoded to linear light. Height gradients tilt the local normal, and the dot product with the actual solar direction determines sunrise at each point on the Moon. The finite angular radius of the Sun softens the boundary. A Lommel-Seeliger and diffuse blend keeps the limb from looking like a matte ball. Earthshine on the dark side peaks at two thousandths of the surface response.

World lighting retains the phase law and atmospheric extinction. A full moon overhead contributes at most 0.19 lux normal to its rays. That light takes the directional light slot after sunset without activating the solar disc, needles, ghosts or bloom. The direct lunar image uses a separate display shoulder with angular antialiasing on sky pixels after reconstruction. This resolves small crescents even at low trace sizes. The Yale stars use their catalogue flux and position at output resolution on clock-driven night skies. The Moon hides stars behind its disc.

Try **time night full** and look towards the rising Moon. **time day** and **time night** keep the selected phase. The clock moves the Moon with the Sun, so the Moon may be below the horizon. A new moon has no visible sunlit face. The clock is an idealized orbit and does not model libration or eclipses. The display model approximates local terrain shading, atmospheric foreground and earthshine. It does not ray trace mountains across the lunar horizon.

See [the eight phases in Play, photographic comparisons and time commands](../../runs/play/lunar-speed/moon.md). Both [lunar maps](assets/README.md) ship inside the DLL.

## Light settings

Open the menu with **Numpad 8** and expand **Light**. Both switches default to off and can change during play. They affect live rendering. The slow reference always traces world geometry.

| Control | Environment override | What it does |
| --- | --- | --- |
| Screen-space paths | `SPECTER_SCREEN_PATHS=on` | Trace secondary light and caustics against the visible layers. Check uncertain shadows against geometry. |
| Screen-space reflections | `SPECTER_SCREEN_REFLECTIONS=on` | Use those layers for glossy reflections and mirror views as well. Leave this off for off-camera reflections and the facing mirrors. |

### What fast changes

**Screen-space size** defaults to **fast**. Use **as set** (`SPECTER_SCREEN_SIZE=custom`) to keep the two resolution sliders in control. See [settings](../specter-settings/README.md). The screen-space switches remain independent. Switching only reflections leaves the trace and neural sizes alone.

With RR enabled and the normal sliders at 100%, fast traces one jittered sample at each of 598 x 336 pixels instead of 1366 x 768. This is 200,928 new camera samples per frame, or 0.192 per output pixel. RR reconstructs a new full-size picture from current light, normals, albedos, depth and motion, with the proper jitter sequence for that grid. If the optional neural renderer runs, it receives the reconstructed picture on a 448 x 256 grid. The renderer transfers its local gain back onto the full-sized RR picture. Every requested neural pass runs per frame. There is no frame interpolation. A missing RR runtime keeps camera samples at display resolution.

### Caustic reconstruction and shadow visibility

A landing stamps its 4 × 4 block on the receiver plane. Only a block with arriving light requests new cells this frame. Empty cells that nobody needs expire after two frames. Existing estimates stay available between arrivals. The projected width comes from the actual lens and zoom. This prevents a wide view from filling the table with subpixel cells sized for the game's narrower camera. The table still holds 1,048,576 entries. The extra eight-band result, cell coordinates and stamps cost 52 MiB.

Live irradiance accumulates in world coordinates with a weight of 1/N up to N = 32, then 1/32 per frame. Movement resets the old and new locations immediately. A separate GPU pass applies a normalized 3 × 3 binomial filter to the eight wavelength bands on the same axis, face, depth layer, level and source. Only the raw mean goes into history. Bilinear lookup combines up to four filtered cells per level. The receiver material then shades the result. The ordinary transmission resolve, Ray Reconstruction or temporal fallback, and optional neural passes follow. The offline reference keeps its unfiltered running mean.

The photon budget is shared across the scene. The world dispatcher uses a square launch grid per active tile subdivision plus exploration. That is neither a fixed sample count at a particular floor pixel nor 32 new traces per frame. Seeing a projected shadow ray leave the screen, cross glass or skip an interval cannot prove that the path to the sun is open. A confirmed opaque triangle in the visible buffer can block light immediately. Uncertain paths use geometry including alpha, transmission, water boundaries and the sky opening test. Bounce and reflection switches remain independent. Camera-only caustics still require the optical surface to be in view.

### Three picture checks in Play, 22 December 2026

[Local captures, logs and frame intervals](../../runs/play/three-pictures/report.md) cover the showcase on an RTX 5060 Ti. The launcher verified build `dada430c103d` on gm_construct. All measurements used 1366 × 768 output, Ray Reconstruction, two neural passes, See sound off and frame generation off. Only the Fast row uses its existing 598 × 336 trace grid. Each row is a repeated pose at day, with about five seconds of real game frames per build, after settling and before capture. The signed difference measures whole-frame time including other passes. Short runs include timing variation.

| View | Original FPS | Installed FPS | Change in frame time |
|---|---:|---:|---:|
| 09, wide | 27.02 | 27.43 | −0.55 ms |
| 09, close | 25.42 | 24.98 | +0.69 ms |
| Pool, underwater | 26.97 | 28.23 | −1.65 ms |
| Newton, wall | 32.44 | 31.22 | +1.20 ms |
| Arch, world | 25.48 | 26.55 | −1.58 ms |
| Arch, Fast | 66.07 | 68.26 | −0.49 ms |
| Live panel | 23.53 | 26.21 | −4.34 ms |
| Camera panel | 25.62 | 23.89 | +2.82 ms |
| Both panels | 26.06 | 26.34 | −0.42 ms |

**Sign 09.** The original table reached 1,047,249 of 1,048,576 occupied slots in the diagnostic close-up. Unlit cells competed with real arrivals. The installed run at frame 640 used 586,630 slots. One primary sample per pixel and the existing 1,048,576 path budget produced 892,865 launches excluding mirror scouts, with 647,835 landings. That is 0.851 launches and 0.618 landings per image pixel on average. A focused patch receives a different density. The new resolve took 1.01 ms. History increased from 16 to 32 stationary updates.

The mean absolute difference between each pixel and the mean of its four neighbours fell from 16.07 to 5.16 out of 255 at the focus and from 7.38 to 1.59 underwater. The mean per-pixel standard deviation across three stationary close-ups fell from 0.41 to 0.22. The shots include a short camera turn, a floor patch, a wall focus and the pool. The pool floor has a broader band of light and a stronger blue shadow. A lens partly outside the Fast view can still lose part of its focus. Use world paths for off-screen optics.

**Arch.** The shadow bars are continuous again. Fast retains different brightness, reflections and edge widths. The mean absolute luma difference from the world image across the floor dropped from 20.61 to 11.56 out of 255.

**Screen test.** A barrel changed sides on frame 3. The old live panel changed on frame 4. The new panel changed on frame 3. The independent camera and its panel already changed on frame 3 in the comparison build and kept doing so. The game's unoccupied 512 × 512 source looks at a tile joint, which can look like a static screen. The final GPU pass stayed near 0.05 ms. The camera-only timing windows spent 11.79 then 14.95 ms tracing caustics, which accounts for most of the difference in that view.

### Cost and visibility

- The camera still needs hardware ray queries to find the initial surfaces. It caches up to three layers through transparent material. Opaque hits reuse that data, including the exact barycentric coordinates of the first camera intersection. This costs another eight bytes per traced sample while either switch is on. Sky openings, alpha ordering, viewmodels and near-edge coverage still require camera geometry. Reprojection checks and the material system can also use geometry.
- A shaded pixel can launch a diffuse or glossy bounce and a separate reflection sample. The live integrator shares later bounces through its lighting cache. Direct visibility tests up to six projected intervals for a definite blocker. A bounce uses seven, caustic segments use ten and reflection segments use eleven. These counts describe search intervals, not new light samples. A mirror, translucent layer or refracted boundary can start another segment.
- A wave of camera samples queues only surfaces that can turn a caustic. The work list reuses reflection scratch space before the reflection pass starts. The indirect dispatch covers these candidates. A smaller user budget samples from the list with area compensation. Light selection, Fresnel, dispersion, absorption, differentials and receiver accumulation still run through the same optical code as world transport. No highlight is drawn to imitate a caustic.
- Both screen-space path sizes use a separate compiled version of the same photon integrator. It starts at the measured surface, follows visible depth layers and skips world tile bookkeeping. Lamp and sun visibility share the shadow check described above. World and reference rendering still trace actual scene geometry.
- Both screen-space path sizes limit optional texture refinement to about 0.1 ms of estimated GPU work per frame and restore at most one cached material per frame. Foreground recognition keeps its existing budget. Detailed surfaces may take longer to finish loading after a turn. The external neural queue can be busy while the graphics queue reports idle time.
- With `SPECTER_TIMES=1`, every 64th eligible frame reports the traced pixel count, queued lighting and reflection work, caustic candidates, landings, occupied receiver cells and cumulative allocation misses. Misses count failed requests, which can repeat for the same cell. The counters share the metering readback. A candidate may miss or fork, so the counts need not match.

Screen space loses information behind the camera, past image edges and behind the stored depth layers. Expect incomplete shadows, light leaks and missing paths in those cases. Use world mode for the optical demonstrations. Lower internal sampling can soften fine geometry and affect moving highlights.

For a stall investigation set `SPECTER_HITCH_MS` to a positive threshold in milliseconds for one launch. This enables every-frame timestamps, reports long intervals between renderer calls and separates the CPU recording time, graphics fence wait and external neural wait. The waits are included in the recording time. A long interval can also include game work and screenshots. GPU timing now has room for 40 labels including final optics. Leave the variable and `SPECTER_TIMES` unset for ordinary play.

## Renderer notes

### Paint Yard materials

The material tool strip is centred at (-3136, 494). Use the same finish on the upright panel and floor. On both comparison racks the brush is on the left and the painted plate is above the red stripe on the right. Use `time day` to hold the lighting. The [paired captures](../../runs/play/paint-optics/comparisons.md) include camera positions, the tool results and the regions used for colour and brightness.

- **Tinted sheets.** A thin alpha coating stays a sheet when the model includes edge caps. A closed refractor still uses its volume and path length. For simple finishes, capture compares texture dimensions and mip colour, modulation, opacity, mask source and whether the surface reflects with the loaded scene. A unique match reuses the declared colour and gloss. This avoids applying an already tinted texture's colour twice. Colours repeated by the model are compared in the encoded texture space. Modulation clipped to white on the prop can recover the original value above one. Moving image feeds and ambiguous matches keep their own draw data.
- **Reflective coatings.** The adapter decodes the environment coefficient from the shader's power curve. The same draw can arrive exposure-scaled or clipped. Its instantaneous strength is unreliable for matching, so a unique matching declaration supplies the coating. Where both draws specify the normal texture's alpha as a gloss mask, they retain that mask and can share the declared roughness, including a full-contrast environment lookup. For a matching opaque surface with no separate normal map, live and cached draws use the same inferred surface maps as the wall, including the transition as recognition completes. The prop keeps its own base texture, UVs and vertex colours. Independent masks and highlight maps stay with their own draws. A fully black diffuse map under a strong, unmasked environment finish indicates an environment-only surface on both brushes and models. The Material tool changes an entity's finish. The mirror and silver rack walls request a planar reflection camera. Their overrides request a reflective model finish. Both reflect geometry in Specter, but a paint override cannot create a camera in the engine.
- **Wireframe.** Triangle wire fills use projected edge distance for ray coverage. Interior rays continue through the mesh. Width follows the ray grid even when the texture footprint is zero. Point and line-list primitives remain separate from this triangle fill mode.
- **Displays.** Moving camera materials use the draw's own render target. Skip the still texture recognizer for those draws. A camera needs a viewpoint rendered by the game. A full-frame material uses Specter's current pre-HUD light at its mesh UVs. Direct panel emission is composed after temporal reconstruction so movement in the source is independent of panel motion. The immutable source includes camera images and physical covers. It excludes live emission. This clips recursive images even with two panels facing each other. No thread reads another thread's output or a previous presentation. The live path reuses the held-emitter word per traced pixel. Its high bits distinguish UV and gain from a camera's exposed RGB10 or an ordinary held light. Physical reflections on the covers still use the ordinary shading path.
- **Screen misses.** A usable live hit wins. Empty probes leave that radiance intact. On a missing transmission segment, or a below-horizon sharp reflection with fill enabled and no usable probe, a geometry query can recover the missing surface. That extra ray is local to the miss. Visible sky stays available, and the diffuse part of a mixed bounce never receives cubemap fill.

On the Paint Yard test at native 1366 x 768, the blue wall and painted plate measured RGB 36/64/117 and 41/71/128. The painted plate previously measured 58/54/59. Chrome's wall-to-plate brightness gap fell from 55.5 to 7.5 display levels and iron's from 28.7 to 5.7. With no usable probes the black region on the mirror rack recovered the ground, from 22.1 to 101.7. The thin panes transmitted light in both runs. These are averages from fixed parts of the [original captures](../../runs/play/paint-optics/comparisons.md).

### Reflectors and optical volumes

Fixed, uncontrolled planar reflector brushes enter the static scene through the game adapter. The renderer uses the same mirror flag for these and captured reflectors. A real landing can keep a solar source tile alive even when its receiver was outside the view. Transparent mesh batches are partitioned by connected component at upload, so a broken sheet cannot change the optical properties of another solid. Each solid uses its own volume-to-area ratio for absorption. For explicit glass the adapter uses the material's optical index, falling back to ordinary glass at 1.5. Cubemap tint alone is not a measurement of that index.

The glass resolve stores transmitted and reflected light separately. It follows the boundary for transmission and the virtual image for reflection. It drops mismatched hit distances and limits old neural colour corrections on moving reflections.

## Filling screen-space reflections

**Numpad 8 > Light > Screen space > Cubemap fill** is on by default. It affects screen-space reflections. When a sharp reflection leaves the picture below the horizon and the game has no usable cubemap sample, the renderer can trace that segment against world geometry. A missing transmission exit can also require a geometry query, independently of reflection fill. These selective queries can add work. Trace resolution, ordinary world reflections and caustic transport stay the same. Use `SPECTER_CUBEMAP_FILL=off` to compare. Switching it live invalidates the old reflection history.

The game adapter reads local probe positions and their original six faces from the map, preferring HDR and then LDR. It tries the map's own default if none work. All-black compiler placeholders are ignored. At load, a one-texel border from the adjacent cube faces keeps linear filtering continuous. The GPU gets the positions and texture indices once with the scene.

A screen reflection hit and visible sky keep their live values. At the viewport edge a smooth weight estimates how much of the reflected pixel footprint falls outside the usable buffer. Only that fraction and rays missing the screen use the local environment. Mirrors and glass retain their original throughput. For mixed glossy and diffuse rays only the glossy term replaces the old background. The sample uses the reflected world direction and blends the nearest two probes, fading the second as it reaches the distance of the third. Daylight scales the baked radiance. A static, low-resolution probe cannot supply live movement, exact parallax or matching illumination behind the camera.

The [fixed-camera GMod comparisons](../../runs/play/quality-controls/results.md#cubemap-fill) use 28 HDR probes from `gm_construct`. At native 1366 x 768 with RR and two neural passes, fill added 0.364 ms per game frame on the indoor reflective glass and 0.579 ms on the reverse view of the polished floor. Both measurements pool two six-second intervals per state. The original concrete floor changes very little. These timings predate the missing-probe recovery. See the [Paint Yard mirror comparison](../../runs/play/paint-optics/comparisons.md) for a map without usable baked textures.

## Native neural path and frame pacing

**Numpad 8 > Neural renderer > Passes** sets 0 to 16 whole passes. Missing counts select two. Zero and the independent master switch bypass the network. The display sharpener no longer overrides neural detail. In the [native GMod sweep](../../runs/play/quality-controls/results.md) with RR and other optional effects off, at maximum detail, Mode 8 and Colour 2x, the last two steps measured 15.828 and 15.079 FPS. Mode 1 with Colour 1x measured 10.336 and 9.740 FPS. The shared ceiling of 16 puts the two settings close to opposite ends of the requested 10 to 15 FPS band. These are measurements of one scene.

When enabled, RR runs once before the stack. The first neural call gets the current frame motion and cut. Each later one uses zero motion and the previous output in the same session. The helper alternates the same two HDR textures, selecting the first by parity. Colour gain above unity runs only at the end. The stabilizer runs once. Older helpers without support for counts above two can repeat the same calls through the CPU bridge.

At 100% in **as set**, the trace and RR output are at the exact display size. The neural network takes whole 16-pixel tiles. On a 1366 x 768 display the previous helper rounded the width down to 1360. Specter now extends the edge to 1376 for every pass and crops the ten extra columns. This guard band does not change ray spacing, FOV or display sampling. The existing Fast preset retains 598 x 336 tracing and a 448 x 256 neural adjustment at this display size.

On Windows the guide pass writes the shared half-float colour and motion textures directly. The composite reads the shared output while keeping the original RR reference. The helper owns each texture between external queue release and reacquisition. Older helpers have a host transfer fallback. Model loading warms the bridge in the background. The first real cut clears warmup history. The primary ray shader also reads the actual acceleration structure layer mask to skip empty layers. It preserves rays for medium exit and the camera's own reflection.

RR, the neural passes and the final colour stabilizer use different histories. Each subsequent neural call processes the preceding result at zero elapsed motion. Static views still advance jitter, paths and history. No frame or neural result is repeated. For diagnosis use `SPECTER_TIMES=1` for pass timings and `SPECTER_HITCH_MS=16.667` for slow-frame details. The latter records game-side Present intervals in microseconds in batches of 64. The game, handoff and submission times overlap. The neural wait spans all requested helper calls. Do not add these nested measurements together.

The game submits zoom, sky state and measurement requests with the captured frame. It receives mesh invalidations and timing reports separately. The optional `specter_flush` export in [Specter's DXVK patch](../../patches/dxvk/0001-host.patch) flushes the current chunk without synchronizing the game thread. The render callback follows in FIFO order. DXVK's submission lock drains preceding submissions before the first half of the Specter frame. Reset, shutdown and hosts without this export retain the synchronous flush.

### Profiled costs on the RTX 5060 Ti

These are medians of the detailed launches at 1366 x 768. RR includes its transitions. The two neural columns are D3D12 queue intervals, including time waiting for the external network. The combined column includes the guides, neural handoff and stabilizer. It already contains all three vendor calls.

| Mode | Motion and input ms | RR ms | Neural A ms | Neural B ms | Combined ms | Primary ms | Caustic paths ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Native before | 0.134 | 3.011 | 5.778 | 5.611 | 15.414 | 2.799 | 3.379 |
| Native after | 0.043 | 3.044 | 5.805 | 5.664 | 15.485 | 2.706 | 3.574 |
| Fast before | 0.040 | 0.986 | 3.183 | 3.075 | 8.083 | 0.727 | 0.945 |
| Fast after | 0.027 | 0.985 | 3.182 | 3.080 | 8.050 | 0.670 | 0.944 |

The ordered handoff reduced the median time the game thread spent in the picture function from 23.936 to 0.071 ms native and from 9.057 to 0.050 ms Fast. The GPU and presenter still do their work. The native combined stage rose by 0.071 ms, leaving only 1.18 ms of a 16.67 ms frame. The Fast combined stage fell by 0.033 ms. A game frame may span multiple rendering-thread calls. In the profiled Fast run the longest in-window PostRender interval was 47.775 ms and the corresponding real D3D9 Present intervals peaked at 27.46 ms. A real-time frame rate alone does not establish smooth delivery.

### Three-launch results

The [performance report](../../runs/play/native60/results.md) includes per-run data, the [frame-time plots](../../runs/play/native60/all-runs.png), the lens and mirror checks and two positions of the moving prop in glass. Both screen switches were on. The physical display was 1366 x 768. Each group uses three launches over the same six stops and pools all measured intervals before computing the low.

| Mode | Before FPS / 1% low | Revised with the same timers | Installed runtime with timers off |
| --- | ---: | ---: | ---: |
| Native | 33.895 / 30.529 | 33.091 / 24.943 | 33.532 / 26.137 |
| Fast | 70.372 / 52.091 | 70.810 / 50.218 | 70.054 / 38.472 |

Under matched instrumentation native took 0.717 ms more per frame and Fast took 0.088 ms less. Both lows fell. The installed game averaged 29.822 ms native and 14.275 ms Fast. Fast still had 106 of 4979 intervals above the 16.67 ms threshold. Disabling GMod's material queue in a separate diagnostic launch produced 71.076 FPS and a 48.115 low. The original queue setting was retained. The renderer changes did not reach native 60 or eliminate Fast hitches.

## Play measurements after the lunar and transport changes

On the same six-view showcase route at 1366 x 768 with both screen switches on, Ray Reconstruction and two neural passes, the revised renderer gave the following game rates. Both grids stayed at their earlier dimensions. Neither frame warp nor frame generation ran. The baseline uses the new Moon before the performance work.

| Mode | Profiled before FPS / 1% low | Profiled after FPS / 1% low | Ordinary Play FPS / 1% low |
| --- | ---: | ---: | ---: |
| Fast | 69.656 / 50.159 | 69.258 / 43.957 | 70.486 / 46.196 |
| Full grid | 31.060 / 26.746 | 33.463 / 27.671 | 33.553 / 29.240 |

Full-grid material work fell from 2.143 to 0.042 ms and lighting from 2.039 to 1.748 ms. RR took 3.041 ms and the two neural passes including handoff took 12.393 ms. Those stages leave only 1.23 ms of a 60 FPS frame for everything else. Fast caustics went from 1.123 to 1.045 ms and lighting from 0.389 to 0.334 ms. The total Fast gain was too small to separate from run variation. Its slowest frames still miss 60 FPS.

The profiled Fast run overlapped a build. Ordinary Play used buffered frame recording with the detailed profiler off. During the six sampling windows seven of 1,671 Fast intervals ran over 16.67 ms, with a worst interval of 45.394 ms. A few long intervals pull down the 1% low. See [measurements, logs and receiver images](../../runs/play/lunar-speed/results.md). The earlier numbers below used a different showcase revision.

With **Frames > Specter presents** turned off, one Fast run using DXVK to present measured 70.050 FPS and a 54.359 FPS low. The standard presenter with a one-frame DXVK queue measured 70.254 FPS and a 46.112 FPS low. These were separate launch overrides. Neither produced a 60 FPS low. The standard presenter remains the default.

## Earlier Play measurements

The six-stop Play route ran at 1366 x 768 on an RTX 5060 Ti with Ray Reconstruction on, frame generation off and no Specter frame cap. The route visits the garden, two facing-mirror angles, the sun mirror, its receiver with the mirror out of view, and the smooth lens. Both sliders were set to 100%. Only fast applies the smaller internal grids described above.

| Lighting and reflections | Neural x2 FPS | 1% low | Neural off FPS | 1% low |
| --- | ---: | ---: | ---: | ---: |
| World | 28.946 | 26.447 | 48.758 | 22.531 |
| Screen reflections only | 29.443 | 24.528 | 50.247 | 21.858 |
| Fast lighting, world reflections | 67.966 | 44.342 | 137.862 | 59.781 |
| Fast lighting and screen reflections | 71.421 | 48.686 | 143.696 | 57.211 |
| Screen lighting, world reflections, full grids | 31.296 | 27.567 | 57.766 | 25.837 |
| Screen paths and reflections, full grids | 31.272 | 23.712 | 59.884 | 27.988 |

The previous screen mode measured 31.458 FPS with a 1% low of 26.341 in a fresh two-pass run. Fast with screen reflections reached 2.27 times that average. Tracing every output pixel still falls short of double. Fast with world reflections keeps objects outside the view and costs about 3.5 FPS in the two-pass test. The two neural passes alone took 12.314 ms on the full grid and 7.053 ms on fast.

These are short local runs, one per configuration. FPS is the number of frames divided by the sum of their intervals. The 1% low inverts the mean duration of the slowest 1% of frames. Background builds can affect lows. These numbers include real game frames only. The launch used frame generation and VSync overrides without changing saved preferences. The tests used the same saved showcase BSP while the installed map was being revised. See [measurements and in-game captures](../../runs/play/visible-speed/results.md).

## Crystal transport

A paintable surface and a shaped crystal take the same optical description. The integer refractive index is in ten-thousandths (10000–30000, default 15168). Spectral spread scales the wavelength departure from that central index (0–4, default 1). Saturation is 0–1, default 1. Linear RGB transmission is 0–1 in each channel, default (0.96, 0.99, 0.97) over 400 world units (1–2000). Surface roughness is 0–1, default 0.02. These are the showcase crown-glass values. Other kinds keep their own properties. See the [Material tool and readback API](../specter-settings/README.md#crystal-paint).

### Why maximum saturation looked solid

The old fallback recovered a blended colour by setting coverage to one minus the weakest transmitted channel. At zero green that became exactly one. Source could then deliver a solid draw instead of a transparent volume. The fallback stays in its translucent range. Specter gets the optical values independently of that blend. For a peak channel P and saturation S, the filter is P + S × (RGB − P). Black selects neutral transmission. The logarithm has a 0.0001 floor for individual missing channels. Saturation cannot change the interface index, Fresnel term, geometry, roughness or coverage. Thick coloured glass can still absorb light, and total internal reflection is physical.

### From declared material to rays

- The game interface exposes a checked per-draw description and a material-indexed scene table. GMod sends the selected recipe in a networked property. A tiny, exactly representable viewport near-depth tag selects a local recipe while the entity draws. The normal depth range is restored immediately afterwards. A catalogue is written once per distinct set of numbers and read on cache misses. No model or map name is involved.
- For closed geometry, both the camera and the light rays use the existing medium, surface reflectance and eight-band absorption code. The slider scales the window-glass dispersion curve about the central index in spectral transport. The existing camera path uses the central index for stable direct views. Roughness uses the existing surface reflection model. There is no separate stochastic frosting pass.
- A measured open painted mesh has no far interface. The capture geometry supplies a reversed back face 10 mm along the inward normal. Only those painted sheets allocate additional vertices and triangles. This approximates a pane. It does not reconstruct missing edge caps or cavities. A closed mesh uses its actual faces. The tint depth sets absorption distance, never thickness. Parallel faces shift the ray and return it parallel to its original direction in air. Flat plates give a projected footprint and edge concentration. A curved lens can instead form a focus.
- Refracting shaders may also have a base texture. Translucent dielectric surfaces use alpha coverage, continuous texture alpha, environment reflection or specular cues and any declared index or physical surface class. Mean linear base colour contributes to volume absorption. The inferred reference length is the measured mean chord 4V/A. Thin closed glass is eligible even when its aspect ratio resembles a sheet. A true mirror, water volume, display or cutout stays on its own path.
- Alpha alone cannot identify an opaque glass-like texture. Ambiguous solids stay solid. Open game meshes without an explicit declaration keep their sheet treatment. Lead frames and cutouts keep their alpha masks. A spatially varied closed texture reduced to one volume colour cannot reproduce a different interior dye at every texel. The game adapter does not infer a spectral laboratory measurement from RGB.

[Fixed-camera GMod comparisons and frame times](../../runs/play/crystal-optics/report.md) cover saturation, paint, transmitted light, the open-sheet check, stock glass, stained windows, clear and tinted panes, a mirror and water.

On the RTX 5060 Ti at 1366 × 768 with RR and two neural passes, the median frame time change across the 16 matched old and new views was −0.30 ms. The largest slowdown was +0.85 ms on the newly transparent Paint Yard wall. In the separate same-build comparison, switching ordinary paint to tinted crystal changed the projected plate, cube and sphere views by −0.02, +0.02 and +0.51 ms respectively. These are four-second samples. The old four-second callback test reported a drop from 20.38 to 15.16 FPS at the tank. The [longer measurement](#tank-frame-pacing) checks the game’s completed frames too. The [full table](../../runs/play/crystal-optics/report.md#installed-build-against-the-original) includes all lows and camera pairs.

### Crystal brush in GMod

**Q → Tools → Render → Material → Use crystal** exposes the same eight values as the crystal description. **Save crystal settings** writes the normalised brush to client data. On fresh launches GMod could forget the archived variables. The addon now restores an explicit save before the tool opens, independently of the selected material. Left click captures the player's current values on that entity. Right click samples all eight values into the active brush, preserving the previous save until another explicit save. The server still checks the stock tool before painting.

The [keyboard and click test](../../runs/play/sun-glass/report.md#crystal-brush) covers the lower and upper limits, a process restart and three separate plates. Both blue plates had index 16200 and RGB (0, 0.4, 1). The amber plate kept index 15168 and RGB (1, 0.2, 0.12). Changing the active brush left the amber paint intact.

### Tank frame pacing

The original 15.16 FPS came from one 65.957 ms interval in GMod's PostRender callback, followed by 23.241 ms. That run did not record individual Presents. In a reproduction with both clocks, the callback reported 64.256 then 26.172 ms while the entire ten-second run had no completed D3D9 Present interval longer than 47.490 ms. The callback can move within a frame. A four-second run around 22 FPS makes one callback the entire slowest 1%.

| Tank glass, native 1366 × 768 | Present FPS / 1% low | PostRender FPS / 1% low |
| --- | ---: | ---: |
| Incoming build, 668 frames | 22.27 / 21.22 | 22.27 / 19.98 |
| Installed build, 657 frames | 21.91 / 21.04 | 21.91 / 19.92 |

Each row pools three ten-second windows with the same view. The [tank comparison](../../runs/play/sun-glass/report.md#tank-glass) includes all windows, short repeats and logs. Use the completed Present intervals to measure game frame pacing. This is separate from monitor scanout. Both builds exceeded the 20.38 FPS target there. The small difference between builds is a decrease. No renderer speedup is claimed. Glass transmission, bounce limits and sampling stayed unchanged.

## World-space sun shadows

**Light → Screen space → World-space sun shadows** is on by default. In live screen-space mode, bit 30 requests the same world visibility query used for ordinary sunlight in full tracing. The direct surface, cached light and sun shaft queries share this decision, including water, coloured transmission, alpha and the sky-opening test. Other sky samples, local lamps, caustic transport and the reflection switch keep their existing rules. Off restores the previous early-out for a confirmed on-screen triangle with a world query when uncertain. Full world mode never sets this flag. Flipping the switch in that mode leaves the render history untouched.

In the 1366 × 768 arch comparison, Fast averaged 68.78 FPS off and 68.85 on. The 1% lows were 63.23 and 62.35 FPS. Two floor shadow bands measured at y = 500 were 41 and 34 pixels wide with either setting and with full tracing. Their centres in Fast were 123 and 361.5, compared with 123 and 360.5 in the reference. The old hybrid test already agreed here. Screen-space indirect light and reconstruction still affect the colours and edges. The [arch captures and timing files](../../runs/play/sun-glass/report.md) use the same camera at a sun altitude of 45° with frame generation off.
