# Numpad 8 settings

Press **Numpad 8** to open Specter. Choose a category, then click a group to expand or fold it. **General** and **Neural renderer** show their controls immediately. Use **All settings** to go back. The top bar keeps **Export logs** and the performance graph available. Below the categories, **Presets** has **Default**, your saved presets, the delete buttons and **+ Save as**.

## Find and edit a setting

Start typing anywhere in the menu when you are not editing a value, or click **Search**. Words can be combined in any order. A search checks labels, locations, saved keys and related terms. For example, `reflection` finds visual reflections and sound reflections, `FPS` finds frame controls, and `parallax` finds **Surface depth**. Both `colour` and `color` work.

- Use the control directly under a result's path. The path and **Open** jump to its group and highlight the setting. **Enter** in the search bar opens the first result.
- Click the clear button to return to the previous view. **Esc** first cancels text editing or clears search, then goes back to the categories, then closes the menu.
- Click a switch or choice to change it. Drag a slider or double-click a number to type a precise value. **Enter** accepts typed values. Right-click a setting to restore its own default.
- Hover for help. **Next map** and **restart** still mean the change needs that event. A launch override takes priority and locks its control.

## Menu tree

Each setting appears once. Indented headings are expandable groups. Presets and log export are actions outside the tree.

```text
General
  Specter, Menu look, Screen, Live shaders folder

Picture
  Resolution & clarity
    Ray Reconstruction, Traced size, Adaptive sharpening,
    Sharpness, Jitter uncleaned
  Surfaces
    Texture sharpness, Material recogniser, Finer textures,
    Surface depth, Endless detail
  Display light
    Screen white, Room light
  Tone & colour
    Tonemapping, Tonemap saturation, Night colour,
    Colour tables (LUT), Exposure

Light
  Tracing
    Path tracing, Light, Light levels
  Screen space
    Screen-space paths, Screen-space size, World-space sun shadows,
    Screen-space reflections, Cubemap fill
  Caustics
    Bent light, Colours that part

Frames
  Timing & latency
    Vertical sync, Frame cap, Cap, Low latency
  Presentation
    Frame warp, Frame generation, Frames made by, Specter presents

Neural renderer
  Neural renderer, Passes, Resolution, Detail, Colour, Mode

Eye & camera
  View & motion
    Seen by, Motion blur, Wide vision, Projection, Horizontal FOV
  Eye response
    Getting used to bright, Getting used to dark, Pupil closing,
    Pupil opening, Night sight, Age of the eye, Colour of the eye
  Glare & halos
    Glare, Glare shape, Halo, Needles
  Sensor
    Sensor, Sensor noise, Sensor noise max intensity
  Lens & focus
    Depth of field, Focus, Iris blades, Lens ghosts, Vignette

Sound
  Playback
    Traced sound, See sound, Sound level, Binaural hearing
  Acoustics
    Reflections and reverb, Diffraction, Path updates
  Fly-bys
    Air fly-bys, Individual fly-bys
```

## Saved settings

Settings still use the same `NAME=value` lines in `specter_settings.txt` beside Specter's DLL. Existing presets in `specter_presets` load with their original keys, units and defaults. Neither search text nor the current page is saved. No migration is needed.

## Screen-space settings

Open the Specter menu with **Numpad 8** and choose **Light > Screen space**. These options apply to live rendering. The slow reference keeps using world geometry.

| Menu option | Environment | Behaviour |
| --- | --- | --- |
| Screen-space paths | `SPECTER_SCREEN_PATHS=on` | Use visible depth layers for indirect rays, local shadow visibility, refraction and caustics. Off by default. |
| Screen-space size | Omit `SPECTER_SCREEN_SIZE` for **fast** or set it to `custom` for **as set** | Fast caps the internal grids only when screen-space paths are on. As set uses both normal sliders. |
| World-space sun shadows | On by default. Set <code>SPECTER_WORLD_SUN_SHADOWS=off</code> to disable. | In screen-space mode, send sun visibility rays through world geometry, including transparent surfaces and sky openings. Off restores the previous visible-triangle test with a world query when uncertain. Full world tracing ignores this switch. |
| Screen-space reflections | `SPECTER_SCREEN_REFLECTIONS=on` | Use visible layers for mirror and glossy reflection rays. Independent of the paths switch. Off by default. |
| Cubemap fill | Default on. Set `SPECTER_CUBEMAP_FILL=off` to disable. | Use the game's local cubemaps to fill gaps in screen-space reflections. Switch it live. |

For a slower GPU, start with **Screen-space paths** on and **Screen-space size** on **fast**. Keep reflections in world space if you want to see objects behind you. Switch both on to limit both kinds of rays to the view. With **Screen-space reflections** and **Cubemap fill** on, the missing part can show the room the game recorded in its cubemap. Baked reflections cannot follow moving objects outside the view. Keep world reflections for those. A lamp, prism or other surface outside the view may lose its contribution. Use world lighting for a complete optical demonstration.

### Cubemap fill

Press **Numpad 8 > Light > Screen space > Screen-space reflections** and leave **Cubemap fill** on. Fully visible hits take priority. At the edge the missing fraction of the reflected pixel can use a probe. The game must supply usable reflection textures. Empty or missing maps keep the previous sky or dark background. A static probe can differ in position, sharpness and lighting from today's scene. This option leaves the trace size, sample count, caustics and neural settings alone. Compare the corners of the polished floor with [fill off](../../runs/play/quality-controls/floor2/back-b.png) and [fill on](../../runs/play/quality-controls/floor2/back-a.png). The [measurement report](../../runs/play/quality-controls/results.md#cubemap-fill) also shows indoor glass and an outdoor pane.

## Neural renderer

Open **Numpad 8 > Neural renderer > Passes**. Drag the slider or type a whole number from **0 to 16**. It snaps to integers. **0** bypasses the neural renderer and leaves Ray Reconstruction independently selectable. The master switch can also bypass it without losing the count. The default is **2**, including old files with no pass count. Old explicit 1 and 2 choices still work. Changes apply while playing. Use `SPECTER_ANORIX_STACK` for the same control at launch.

The first pass uses the cleaned picture. Each further pass processes the preceding result. Adaptive sharpening can now be off while neural detail stays active. Raising the count increases frame time and can exaggerate fine contrast. It leaves the trace and neural resolution settings unchanged. See [measurements on the Play copy](../../runs/play/quality-controls/results.md).

## Resolution

Fast keeps the display resolution. With Ray Reconstruction available it caps the length of each traced axis at 7/16 of the display. Without RR, camera samples stay at display size. When the neural renderer is on, fast caps its enhancement grid at 33%, snapped to whole tiles. Both caps respect lower slider values. At 1366 x 768 with both sliders at 100%, this means a 598 x 336 trace, RR to 1366 x 768, then a 448 x 256 neural correction applied to the full reconstructed picture. Fine geometry and small moving highlights may lose detail.

For native tracing, choose **as set** and set **Picture > Resolution & clarity > Traced size** to 1. Set **Neural renderer > Resolution** to 100% for the full enhancement pass. The environment equivalents are `SPECTER_SCALE=1` and `SPECTER_ANORIX_SCALE=1`. At 100% on a 1366 x 768 display, all active neural passes use a 1376 x 768 texture. The right edge is repeated into ten guard columns and cropped after inference so no display pixel is lost. The two sliders are preserved across mode changes. The path switches do not alter frame generation, neural pass count or the saved trace budget.

Both sizes now use the same dedicated screen-space caustics pass and spread background material work across frames. No extra switch is required. For comparisons with real game frames, turn off frame generation, frame warp, frame caps and VSync. Neither size makes changes to those settings.

To try direct DXVK presentation, turn **Frames > Presentation > Specter presents** off and restart. This disables Specter's frame generation and warp. It retains RR and the selected neural pass count. In one Fast run on the RTX 5060 Ti it gave a 54.359 FPS low at 70.050 FPS average. Results can vary. Leave this on to use Specter's frame controls.

See [the renderer notes](../specter-render/OPTICS.md) for measurements and limits.

## Crystal paint

1. In GMod, hold **Q** and open **Tools → Render → Material → Use crystal**. The brush belongs to GMod's tool menu. **Numpad 8 → Light → Screen space** controls world-space sun shadows independently.
2. Click the number beside a slider, press **Ctrl+A**, type a value and press **Enter**. Use **Save crystal settings** to remember the eight numbers for the next launch. If Q stays open after typing, tap Q once.
3. **Left click** a prop or editable wall panel to paint it. To copy an existing crystal, **right click** it and then **left click** a different object. Sampling replaces the active brush. It leaves the saved brush and earlier pieces alone.
4. **Reload** removes a stock prop's override. On a showcase crystal use **Edit Properties → Glass** to change the glass itself. Choosing a kind restores that kind’s recipe.

| Material control | Range | Default for crown glass |
| --- | --- | --- |
| Index × 10,000 | Integer 10000–30000 | 15168, meaning 1.5168 |
| Spectral spread | 0–4 | 1, the usual wavelength separation |
| Tint saturation | 0–1 | 1, the full specified tint |
| Red, green, blue transmitted | 0–1 each, linear | 0.96, 0.99, 0.97 |
| Absorption depth | 1–2000 world units | 400 |
| Roughness | 0–1 | 0.02 |

Tint is the fraction of light remaining after travelling the chosen depth. A longer depth makes a given object paler. Saturation zero equalises the channels at their brightest value. Full saturation keeps the chosen channel ratios. A zero channel is a colour filter. All three at zero select neutral glass. Index 10000 matches air, so there is no visible bend. Roughness controls the reflected highlight. Spread controls dispersive light paths when spectral splitting is enabled.

A paint tool can use the server-side API below after its normal permission check. Readback is available on either side once the entity has replicated. Omitted fields take the defaults above. Native GMod glass entities also accept their usual decimal index through Edit Properties.

```lua
local recipe = SpecterCrystal.Set(entity, {
    ior = 16200, dispersion = 1.6, saturation = 1,
    tint = Vector(0, 0.4, 1), depth = 5, roughness = 0.05
})
local current = SpecterCrystal.Get(entity)
```

The live brush uses the client variables prefixed with `specter_crystal_`. Save writes one recipe to `garrysmod/data/specter_crystal_brush.txt`. On startup the addon reads that recipe if present, leaving the stock material selection (`material_override`), renderer settings and presets alone. Select **Use crystal** to paint with it. A painted entity carries its own settings, including when duplicated. The stock tool can only target editable entities. Immutable world geometry still requires an authored material or an adapter that exposes the surface. See [crystal transport and measurements](../specter-render/OPTICS.md#crystal-transport).
