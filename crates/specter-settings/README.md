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
