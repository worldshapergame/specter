# Walking the Specter showcase

Launch Play Specter.bat and load **specter_showcase**. The first sign is a little to the left of spawn. Look for an orange number on each dark steel panel. You can visit the stops in any order. The labels stay at the exhibits, including when you turn away.

| Signs | Where to go | What to look or listen for |
|---|---|---|
| 00–02 | At spawn and above the two banks of controls on your right | Set the time, speed up the day or choose a moon phase. **Use** is normally E. |
| 03–04 | Both ends of the long bench ahead | Compare the four prisms and move the glass shapes. |
| 05–06 | The two rooms on the west side | Compare a lamp shining on a sphere with a narrow beam through a prism. Find colour reflected onto white blocks in the open room. |
| 07–09 | Beyond the coloured room | Find the focal patches from the faceted lens, sphere and smooth lens. |
| 10–17 | Inside the glass garden | Lift the shells, compare the checkerboards through a slab and cube, and look through the coloured panes. Walk around the sun prism, gem, bottles and mirror. |
| 18–20 | Behind the garden, moving east | Enter Newton's room from its east side. Look through the aquarium at the rocks. Take a flashlight into the black passage. |
| 21–24 | Follow the eastern edge back towards spawn | Dive at the deep end of the pool. Look at the floor in the shallows, step between the facing mirrors and enter the stained glass room. |
| 25–28 | South of spawn | Follow the brick path past the open hall. Try the **MUSIC** button at either speaker arch. Use the same button to stop it. |
| 29–32 | Turn right in the courtyard | Play the radio behind the disc or door. Aim at the door itself to slide it. Compare the wood and steel sheets from the striped marks. |
| 33–34 | At the far end of the brick walk | Start the radio by each entrance. Compare the short echo in the carpeted room with the tail in the long concrete hall. |
| 35–36 | Across the courtyard and to the left of the entrance | Start the moving speaker beside 35 and listen from the stripe. Turn it off. Start the underwater speaker beside 36 and descend the steps. |

## Lantern Quay · stops 37–77

From spawn, go around the left end of the time controls. Turn east and walk between the facing mirrors and the stained glass room. The arch with the **37** plate leads straight through to the water. Start at the original **Day** setting for sunlight through the signal window. The numbered plates mark a loop. The short timber pier is an out-and-back detour.

Each numbered plate gives a short viewing or listening tip. Where two exhibits work best together, the sign points you to the other stop by number.

| Stops | Walk | What to compare |
|---|---|---|
| 37–40 | Pass through the brick arch and turn right to face the open pergola. | Look up at the curved masonry. Follow the rafters’ shadows across the paving. Look for sky in the gaps between leaves. |
| 41–44 | Keep the lighthouse on your left. Walk out on the timber pier and turn right. | Compare the reflected tower in the sheltered basin with the bobbing dinghy on the other side. Look down at the cut stone, deck grain and mooring fittings. |
| 45–48 | Double back to the promenade and go east. The white shelf drops away at 46. Continue around the right end of the dock. | Look through shallow water at the tile lines. Swim down past the striped piles, look back up and climb out by 46. Face the falling water under the small arch. At 48 look along the channel to compare the markers at different distances. |
| 49–52 | Head south past the apron and turn right under the canopy. Walk all the way around the display case. | Find the wet edge in the brick paving. Sidestep to line up the ribs behind the fuel cans in clear and amber glass. Check the same cans from the back. |
| 53–56 | Face the harbour windows. Move left along the glassworks, then turn towards the south wall. | Compare the cracked pane and frosted sash with their clear neighbours. Look at the stripes through the round lens. Find the colours cast by the tall signal window. |
| 57–59 | Turn back towards the harbour and follow the window wall to the west arch. | Look through the thin red signal blade. Compare the backlit folds of the hanging sail with the pile of the velvet on the cutting table. |
| 60–63 | Enter the fitting shop. Look down towards the windows, then face the trolley rail on the opposite wall. | Look for tile joints, window reflections and the moving hook in the wall mirror. Compare its shadow and its reflection as it crosses the bay. |
| 64–68 | Follow the tool bench left. Round the silver ball and turn past the red floats towards the loose drums. | Compare brushed steel and chrome. Watch the room bend across the facets of the sphere. Check the highlight on the red plastic bottle. Move a drum with the physics gun. |
| 69–73 | Take the south doorway and wind around the baffle. Turn east along the machinery hall. | Check the sheltered face by the red wall. Compare the point lamp and narrow spot. Look at the two colours overlapping on pale plaster. Look down beneath the hanging grate. |
| 74–75 | Wind between the brick partitions, then look back across the pumps. | Compare the paired warm shafts with the isolated blue-white beam. Turn off your flashlight for this test. |
| 76–77 | Pass through the last bends and out to the water. Turn right onto the timber terrace. | Look up by day and under a full moon. Use the existing time controls at spawn, or use `time midnight full` and `time day` in single-player. Follow the quay north past the wet apron and turn left for the return arch. |

### How the comparisons work

The sheltered basin uses a flat water normal. The tidal side has an animated Source water material, a rocking boat, a refracting outflow and a deeper fog volume. Compare the shoreline from the pier with the view at the foot of the spillway. The boat motion and spray are scripted.

The grate at 73 sits between a live Source projector and the floor. The two warm shafts and the blue beam use real spotlights, steam and translucent layers of the stock smoke sprite. The harbour has a fog controller and distant haze layers. The visible shafts and haze demonstrate how the game draws these materials. They are art-directed approximations of scattering.

### Local playthrough

The quay photo index (`runs/play/quay/final/README.md`) on the Play PC has all 41 stops, including both sides of the fuel case, the underwater view and pairs of frames showing movement. The route log (`runs/play/quay/final/walk.txt`) records a walk from spawn back to the arch. The player used normal collision and movement throughout. The camera visits for the photos were separate.

In the timed walk the district averaged **24.5 FPS** over 118.7 seconds at 1366 × 768 with native tracing on the RTX 5060 Ti. The glassworks averaged 21.6, the two basins 22.9, the fitting shop 24.6, the boiler hall 26.1 and the promenade 27.2 FPS. These measurements used the standard game projection and exclude the approach from spawn and PNG writes. The renderer is under active development, so another build or lens setting can change the results.

For a lighter setting, try **Picture → Traced size → 0.67**. The sail curtain view measured 16.7 FPS at native size and 22.4 FPS in a separate launch at 0.67. The renderer build changed between launches. These are individual samples, and the 0.67 check did not change the saved settings. The final installation captures (`runs/play/quay/installed/review-install.png`) include the gate, curtain, glossy floor, round reflector and spillway.

## Echo Yard · stops 78–86

Follow the brick path south under both speaker arches. Keep going past **35** and under the travelling speaker rail. The gate opens onto the harbour signal range at **(640, -3808, 0)**. Turn off any gallery radios first. In the Sound menu (numpad 8), enable **Traced sound**, **Reflections and reverb** and **Diffraction**. Headphones make the directions easier to hear.

| Sign | Where to stand | What to try |
|---|---|---|
| 78–79 · Echo Yard and Signal trials | At the rail, then just inside the brick gate | Aim at a red button and press **Use** (normally E). A dry hit repeats every three seconds. Press again to stop. Starting another yard source cancels the last one. |
| 80 · Bowl or shell? | Straight ahead, on the red and white stripe at **(640, -4630)** | From the same spot, press **BOWL** on the right, then **SHELL** on the left. Both horns play the same knock at the same distance. Wait for the return between switches. Their local buttons show the same state. |
| 81 · Stone bowl | To the right, past the horn and between the curved seats | Compare the three stripes. Listen for several returns bunching together at the centre, then spreading out as you move sideways. |
| 82 · Steel shell | To the left, inside the high metal curve | Walk across the back stripe. Listen for the short, closely spaced returns changing as you leave the middle. |
| 83 · Timber bends | Further left, inside the staggered wooden arcs | Start **KNOCK** and stand on the light square behind the front fin. Move to the square by the open edge to hear the direct sound again. |
| 84 · Split rock | At the far left under the hanging bell | Start **BELL** and compare the open marking with the smaller pockets between the broken faces. |
| 85 · Barrel vault | At the far right under the brick arch | Start **CLAP**. Walk from the threshold to the middle of the vault and listen to how long the sound hangs in the air. |
| 86 · Ball run | Between the vault and bowl | Pick up a football with the gravity gun. Drop or roll it at the stone curve and follow the impacts. There are two more at the steel shell. Map cleanup restores them. |

[Echo Yard](showcase_echo.py) uses solid brush facets for the curves, including the underside of the vault. Stock components and the [gallery switches](../gmod/README.md#echo-yard) supply the sound sources. Specter calculates the early paths on individual faces and estimates the late decay from the space around the listener. There are no scripted echo copies or room presets.

## Slipstream Rail · stops 87–95

Turn off the travelling speaker at **35**. Walk south under its rail to **87**, between the two equipment racks. The opening leads to a low red console. The brick walk to Echo Yard stays open on the east side.

Enable **Air fly-bys** in the Sound menu (numpad 8). Stand on the white cross at **(0, −3090, 2)**. Press **E** on a button or its plate, then look back at the cross on the track wall, facing south. An amber insert marks the selected pass. You have 1¼ seconds to turn. Each pass ends on its own. Press again to cancel or choose another button to replace it. Keep your feet on the cross for all comparisons.

| Sign | Button | Listen for |
|---|---|---|
| 88 | STEEL and POLY | Try each one-metre strip separately to hear the difference. Press both before the first launches for a side-by-side pass at the same speed. |
| 89 | SLOW and FAST | The same seven-link taper starts at 28 m/s. Only FAST accelerates to 44 m/s. Listen for a crack near the mark. |
| 90 | ROPE | The fast swing again with an even line. Listen for a swish without the crack. |
| 91 | SPIN | The low beat of the three passing blades. |
| 92 | TO R and TO L | Follow the thin rod at ear height. Listen for the change in pitch and which ear hears it first. |
| 93 | HIGH R and HIGH L | Keep facing the wall. The same rod now passes directly overhead in each direction. |
| 94 | 15 m/s and 30 m/s | Compare the rush from the same PHX football at double the speed. |
| 95 | SAW, CRATE and PLATE | Compare the profiles of three objects at the same speed. Look at the full-size examples on the rack. |

The [rail](showcase_flight.py) extends from x = −760 to +760 at y = −3220. The listening mark puts a standing player's ear 130 units from the lane. The overhead passes run at y = −3090, 60 units above that ear. The [moving props](../gmod/specter_glass/lua/specter/flight.lua) produce no sampled sounds.

## Whispering Gallery · stops 96–98

Back in Echo Yard, switch off any horns. From the **Barrel vault (85)** follow the brick walk west past **96** at **(−1456, −4276)**. Go down the stairs and through the automatic shutter. The steps on the other side come up inside the oval beside **97**.

The clapper starts when someone enters. Follow **98** to the **white cross (−4156, −4256, 2)**. Stand upright at its centre and face south toward the **red cross (−4156, −4568)**. Wait for a fresh knock. Listen for the first reflection about a quarter second later, then for a series of quieter knocks about half a second apart. Step sideways beyond the ring between strokes to compare.

Press **E** on **RAM** to your right to stop the clapper and let the last knock fade. Press again to resume. Each fresh strike is six seconds apart.

The [oval](showcase_whisper.py) has 896 solid faces of polished steel tangent to an ellipse. The entrance passes underneath them, leaving the wall continuous at ear height. The direct path is 312 units. Each tangent point gives a 3,328-unit path from red to white. At 343 m/s that puts the ideal first reflection 223 ms behind the direct knock. Each round trip through red and back to white adds 6,656 units (169.1 m), or 493 ms.

## Paint Yard · stops 99–103

Follow the west edge of the glass garden between **Colour bounce (06)** and **Sun lens (07)**. At **99** take the brick gate at **(−1536, 400)**. The sound strip is in the middle of the yard at **(−3136, 494)**.

1. In Sandbox hold **Q**, open **Tools → Render → Material** and filter for **paint_** to see the showcase finishes. Clear the filter to include stock choices.
2. At **100**, left-click the long floor plate and the upright square separately. Walk along the strip. Strike the panel to compare impact sounds. Try the same steps on a second finish. **R** resets the plate and its physical surface.
3. At **101**, compare the paired samples around the perimeter. The left half is a piece of wall. The right half, above the red stripe, is a paintable prop. Right-click a plate to copy its finish, then left-click a test surface. The two sides start on the same finish. Map cleanup restores the pairs.
4. On the way from the gate to the sound strip, look right at **102**. Face north from **(−2432, 464)** to see the plate above the red stripe. Step 200 units left to **(−2632, 464)** to compare the fixed screen wall. Both show the previous game frame once across a 192 × 108 face. A screen visible inside its own picture is normal. Look for uninterrupted edges.
5. **103** marks the camera sample to the right of the red plate. It looks across the sound strip. Use the stock Material tool entries `models/screenspace` for the full frame and `models/rendertarget` for the camera. The two effects fit one image to the yard plates. Other finishes keep their normal texture scale.

The [yard builder](showcase_materials.py) reuses the map's mounted or packed textures. It generates a model material and a matching catalogue entry for each of 50 finishes, including the gallery sheets. Volume water, decals, particles, level tools and printed button faces are outside the building palette. The north rack starts at the northwest corner. Continue along the south, west and east racks for wood, fabrics, metal and glass.

The [map add-on](../gmod/specter_glass/lua/autorun/specter_materials.lua) gives the yard plates a matching compiled surface so footsteps, impact traces and traced sound agree. Allow a couple of seconds after painting for Specter's collision scan. Visual effects such as wireframe keep the original surface. A model carrying a mirror finish cannot create the map's planar reflection camera. On an ordinary spawned physics prop the add-on can change the physical material, but the model's compiled footstep surface can still take priority. Existing map exhibits keep their own setup.

## Hearing the radios

Enable **Traced sound** in Specter's Sound menu (numpad 8). Get close, aim at a **MUSIC** button and press **Use** (normally E). The plate reads **ON** while the music loops. Press again for **OFF**. All ten switches start off and work independently. Leaving a room keeps its radio playing. For the clearest comparison, switch one off before starting the next.

The [Specter sound gallery guide](../gmod/README.md) explains what to listen for and how the controls work.

## Sign locations and recent changes

* At **02**, use FULL and NEW at midnight. The crescent is below the horizon at that hour. **10** now faces the aisle beside the tubes. At **16** the five glass props start at counter height so they can be picked up intact. **18** points to the spectrum on the wall.
* **26** stands beside the brick path, leaving the crossing between the mirrors and the stained glass room clear. **45** directs swimmers to the exit at **46**. The dive sign stands to one side of the stairs, leaving the entire landing open.
* In the fitting shop, **68** stands beside the drums so the physics gun has a clear shot. **69** leaves the red wall visible. **73** is on the same side of the partition as the grate. Read **74** and **75** on the approach to each beam.
* **79** faces the path beyond the gatepost. **97** faces the top of the stairs under the oval's east lamp. **100–103** use smaller numerals inside the same orange tabs.

## All 104 stops in walking order

The board titles and reading prompts below follow the in-world numbering. At a listening mark or inside a room the entrance board may be behind you.

| Stop | Sign | What to try |
|---|---|---|
| 00 | Specter tour | Glass garden ahead. Turn right for sound. |
| 01 | Time controls | USE sets time or speed. Watch shadows move. |
| 02 | Moon phases | Set midnight. Try FULL, then NEW. Look up. |
| 03 | Prism bench | Compare the prisms. Which bends light most? |
| 04 | Glass samples | Move a lens in sunlight. Watch its focus shift. |
| 05 | Two lamps | Find the ball's bright dot and the prism's rainbow. |
| 06 | Colour bounce | Look for red and green on the white blocks. |
| 07 | Sun lens | Find where the lens focuses sunlight on stone. |
| 08 | Glass sphere | Look beside the ball for an arc of sunlight. |
| 09 | Smooth lens | Compare its focus with the faceted lens at 07. |
| 10 | Domes & tubes | Lift a glass tube. Watch straight lines bend. |
| 11 | Glass slab | Sidestep. Watch the grid shift at the glass edge. |
| 12 | Colour filters | Compare the light under the three tinted panes. |
| 13 | Glass cube | Watch grid lines bend at the cube's corners. |
| 14 | Sun prism | Find the rainbow where sunlight leaves the prism. |
| 15 | Cut gem | Walk around the gem. Watch each face flash. |
| 16 | Glass bottles | Lift a bottle. See lines bend around its neck. |
| 17 | Sun mirror | Find the patch of sun the mirror casts below. |
| 18 | Newton's room | Find the prism. Look for its rainbow on the wall. |
| 19 | Aquarium | Look down at the stones. Do they seem closer? |
| 20 | Blackout room | Round the dark turns. Shine a light on the glass. |
| 21 | Deep pool | Dive and look up. Find the circle of sky. |
| 22 | Shallow pool | Look for bright ripples of light on the tiles. |
| 23 | Facing mirrors | Stand by the gem. Count its copies in each mirror. |
| 24 | Stained glass | Step in. Match a pane to its colour on the floor. |
| 25 | Open echo hall | Go in on the left. Fire once and count echoes. |
| 26 | Brick path | Turn right. The bricks lead to the music arches. |
| 27 | Speaker arches | USE toggles MUSIC. Pass under both horns. |
| 28 | Sound gallery | Try the MUSIC buttons. Rooms right. Pool left. |
| 29 | Steel disc | Start MUSIC. Tap the disc to hear it ring. |
| 30 | Sliding door | Play MUSIC. Press USE on the door. Listen again. |
| 31 | Wood wall | Stand on the stripe. Listen for high notes. |
| 32 | Steel wall | Play the tune here. Compare treble with 31. |
| 33 | Carpeted room | Stop MUSIC inside. Hear how fast the echo fades. |
| 34 | Concrete echo hall | Stop MUSIC. Compare the echo with room 33. |
| 35 | Moving speaker | Play MUSIC. Hear pitch drop as the horn passes. |
| 36 | Sound pool | Play MUSIC. Dive below. Do high notes fade? |
| 37 | Lantern Quay | Walk through the arch. Find the striped beacon. |
| 38 | Brickwork | Follow the brick rows up to the stone arch. |
| 39 | Sun & shade | Trace a rafter's shadow. Where does it soften? |
| 40 | Leaf edges | Look through the ivy. Find sky between leaves. |
| 41 | Still basin | Find the upside-down tower in the water. |
| 42 | Dressed stone | Trace the joints along the stone rim of the pool. |
| 43 | Pier timber | Follow the wood grain to a mooring cleat. |
| 44 | Tidal water | Watch the dinghy bob over the shallow tiles. |
| 45 | Shallows | Trace the tiles below. Climb out at 46. |
| 46 | Dive stairs | Swim past the posts. See stripes fade to blue. |
| 47 | Spillway | Follow the falling water to the foam at its base. |
| 48 | Sea haze | Look along the channel. Which posts fade first? |
| 49 | Wet apron | Find where the bricks stop reflecting the sky. |
| 50 | Clear plate | Step sideways. Watch the ribs shift in the glass. |
| 51 | Tinted pane | Compare the cans behind clear and amber glass. |
| 52 | Two sides | Walk round the case. Find the same fuel can. |
| 53 | Storm damage | Focus on the grime, then the roofs beyond. |
| 54 | Frosted glass | Which pane blurs the roofs across the water? |
| 55 | Round lens | Follow a stripe through the ball. See it curve. |
| 56 | Signal window | Match the coloured light to the panes above. |
| 57 | Signal blade | Look through the red fin, then past its edge. |
| 58 | Sail curtain | Look for the window through the fabric folds. |
| 59 | Velvet | Look along the velvet. See its fibres catch light. |
| 60 | Glazed tile | Follow a grout line around the tiled counter. |
| 61 | Polished floor | Look down. Find the windows in the floor. |
| 62 | Silver mirror | Compare the crate with its mirror image. |
| 63 | Moving hoist | Follow the crate and its moving shadow. |
| 64 | Brushed steel | Look along the steel. Find fine brush marks. |
| 65 | Chrome | Find a strip of sky on each curved tank. |
| 66 | Round reflector | Move past the ball. See the room bend around it. |
| 67 | Glossy plastic | Sidestep. Watch a glint cross the red bottle. |
| 68 | Loose cargo | Lift a drum. Track its shadow on the floor. |
| 69 | Colour bounce | Find the shaded block. Look for a red tint. |
| 70 | Point light | See how the wall dims away from the lamp. |
| 71 | Colour mix | Find the purple patch where red meets blue. |
| 72 | Spotlight | Trace the edge of the light around the winch. |
| 73 | Grate shadow | Look up from the grid to the grate casting it. |
| 74 | Boiler dust | Look across the beams. See dust catch the light. |
| 75 | Single beam | Follow the blue beam to the valve below. |
| 76 | Sky terrace | Compare the skyline by day and at midnight. |
| 77 | Moon watch | Set a full moon at spawn. Find it above the quay. |
| 78 | Echo Yard | Go under the rail. Follow the brick path. |
| 79 | Signal trials | USE starts a pulse. Press again to stop. |
| 80 | Bowl or shell? | Switch horns here. Which echo comes first? |
| 81 | Stone bowl | Try all three stripes. Where do echoes meet? |
| 82 | Steel shell | Cross the back stripe. Where is it loudest? |
| 83 | Timber bends | Hide behind a fin. Hear the knock round its edge. |
| 84 | Split rock | Walk past the gaps. Does the bell fade faster? |
| 85 | Barrel vault | Follow the arch. Listen for a long, fading clap. |
| 86 | Ball run | Roll a ball at the curve. Listen for each bounce. |
| 87 | Slipstream Rail | Stand on the cross. Press E. Face the rail. |
| 88 | Steel / plastic | Same size and speed. Which strip rings? |
| 89 | Slow / fast bend | Try both swings. Hear the tapered tip crack. |
| 90 | Even rope | Compare ROPE to FAST. Does this line crack? |
| 91 | Propeller | Three blades spin. Listen for a low beat. |
| 92 | Across the lane | Face the rail. Track the pitch as it passes. |
| 93 | Overhead | Try both HIGH keys. Listen above your head. |
| 94 | Ball speed | Try 15 then 30 m/s. How loud is the rush? |
| 95 | Same path | Compare saw, crate and plate at one speed. |
| 96 | Whispering gallery | Take the stairs under the steel oval. |
| 97 | Two foci | The oval sends sound red to white and back. |
| 98 | Listening focus | Stand on white. Use RAM to stop or start. |
| 99 | Paint yard | Take the west gate. Bring the Material tool. |
| 100 | Sound strip | Paint the floor and wall. Walk here. Hit the wall. |
| 101 | Matching finishes | Left is the real wall. Paint the right plate. |
| 102 | Full frame | Wall left, plate right. Check all four edges. |
| 103 | Yard camera | This screen looks back at the sound strip. |

## Building the signs

[showcase.py](showcase.py) places the architecture and calls [showcase_signs.py](showcase_signs.py). Each entry in `SIGNS` specifies the plate centre, facing direction, title, two lines and mount. Numbering follows the list. The boards use the game's Hunter plates, with station posts for standing signs. The other panels sit on top of the time controls or attach to a wall or lintel.

The builder triangulates Inter Bold outlines into static letter meshes. StudioMDL compiles the lettering and plate inserts. Stock materials supply the steel, white lettering and orange number tabs. The map packs the compiled models into its BSP. The client needs no tour font, HUD hook or text rendering script. The sound gallery script operates the audio exhibits.

To rebuild from the repository root with the original optical finishes already staged, run

```powershell
python tools/maps/showcase.py --reuse-materials --compile --install testbed/Play/GarrysMod
```

The build uses the Source tools in `testbed/GarrysMod/bin`, Python with NumPy, fontTools and Shapely 2.1 or later with constrained Delaunay triangulation. It reads `inter-bold.ttf` from the build game's workshop font cache. Pass `--sign-font` with the path to an Inter Bold TrueType file if that copy is missing. On a clean checkout omit `--reuse-materials` for the first build to prepare the original optical exhibit finishes. New sign builds generate no textures.

The [assets](assets/README.md) include a pre-recorded radio loop and premade surface scans. The builder always stages these, including with `--reuse-materials`. The two **MUSIC** inserts use the same physical lettering as the tour signs. The button, plate and post are mounted GMod models.

The install step copies the BSP, the sound gallery script, the [rail movement script](../gmod/specter_glass/lua/specter/flight.lua), the [ceramic clapper](../gmod/specter_glass/lua/specter/whisper.lua), the [quay script](../gmod/specter_glass/lua/autorun/specter_quay.lua) and the paint add-on with its generated Lua catalogue. Players using the installed Play copy only need to load the map.

[Lantern Quay](showcase_quay.py) uses mounted Half-Life 2 and Garry’s Mod models, stock glass, roofing, brick, water and particle textures, PHX metal and plastic finishes, and the same [photographic scans](assets/README.md) as the garden. The new materials reference those assets directly. The `--preview` option shortens visibility and lighting compilation for layout review. Leave it off for the full lighting bake.
