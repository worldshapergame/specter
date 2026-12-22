# Specter sound gallery

Open **specter_showcase** with Play Specter.bat. In the Specter menu (numpad 8), enable **Traced sound** before starting a radio. Follow the [numbered tour](../maps/README.md) from spawn past the time controls, then turn right onto the brick path.

## Playing the radios

Stand within arm's reach of a **MUSIC** plate. Aim at the red button or its label and press **Use** (normally E). **ON** has an amber background. A second press restores **OFF** in white. Each switch controls one speaker. You can leave a radio playing and move around it. For a fair comparison, play one at a time and keep your volume steady.

| Sign | Switch | Listening test |
|---|---|---|
| 27 | On the left of each arch as you approach | Hear the radio in open air. Turn around under the horns and walk away while it plays. |
| 28 | Directions at the courtyard entrance | Turn right for the six wall and room controls. Go straight for the rail and left for the pool. |
| 29 | On the pier next to the steel disc | Listen through the disc. You can still hit it, shoot it or press **Use** on the blade to hear it ring. |
| 30 | Beside the door | Start the radio, stand by the threshold and press **Use** on the door. Press again when clear to close it. The button controls the radio separately. |
| 31–32 | On the wood and steel surrounds | Stand in the centre of each striped mark. Both sheets are ⅛ inch thick. Listen to the loss of treble through the steel. |
| 33–34 | At the two room entrances | Walk inside each room. Stop the music to hear how the tail dies away against fabric and concrete. |
| 35 | Beside the moving speaker sign | Stand near the middle of the rail facing the speaker. Its pitch rises on approach and falls as it passes. |
| 36 | At the top of the steps | The horn is under water on the far wall. Start it on deck and descend the steps. Listen again with your head submerged. |

## Echo Yard

Continue south under the rail at 35. The [walking guide](../maps/README.md#echo-yard--stops-7886) covers the comparison stripe, five listening stops and the football racks. The existing music buttons remain independent. Stop any radios before trying the yard.

Seven **Use** controls operate five fixed sources. Each station has its own switch. The two switches at 80 share state with 81 and 82. The server moves the physical button and changes the **ON/OFF** inserts on both copies. Only one yard source can repeat at a time. The server sends a single positional event every three seconds to listeners in acoustic range. The client plays one stock mono sample at the horn mouth or under the bell.

| Plate | Installed GMod sound under `sound/` |
|---|---|
| BOWL and SHELL | `physics/wood/wood_plank_impact_hard3.wav` |
| KNOCK | `physics/wood/wood_box_impact_hard6.wav` |
| BELL | `buttons/bell1.wav` |
| CLAP | `physics/metal/metal_solid_impact_hard1.wav` |

The four PHX footballs use ordinary prop physics. The control script neither moves the balls nor supplies impact sounds. The curved reflectors use the gallery's scans and mounted game textures. The bell is the mounted Inferno model, the horns are Half-Life 2 speaker clusters and the switches use the radio hardware.

## Slipstream Rail

South of the moving loudspeaker, **87–95** share a listening cross and 15 physical switches. See the [walk and comparisons](../maps/README.md#slipstream-rail--stops-8795). Enable **Air fly-bys**. The gallery switch arms a single [pass](specter_glass/lua/specter/flight.lua) and clears it on completion, cancellation or map cleanup. The operating script supplies no audio events. The air model observes the moving bodies.

The stock cleaver lacks a usable physics body. It and the PHX plastic panel use matching 39.37 × 2.4 × 0.25 unit collision boxes with metal and plastic surfaces. Each line uses seven parented Hunter sections with rubber surfaces. A travelling bend changes the axes while keeping the ends together. A 12-to-1 taper and an even rope expose different outlines to the tracker. A single rigid model cannot convey these changes. The PHX propeller spins under VPhysics at 2,900 degrees per second. The other passes use server-controlled entity motion.

## Whispering Gallery

Follow **96–98** west from the Barrel vault using the [walking guide](../maps/README.md#whispering-gallery--stops-9698). The **RAM** control beside the white cross is armed at map start. It uses the same physical button and ON/OFF inserts as the horns. Press **E** to stop or restart it. Leaving the room pauses new strokes while the room is empty.

The [server mechanism](specter_glass/lua/specter/whisper.lua) releases a sliding clapper every six seconds. It uses two stock Half-Life 2 ceramic mugs with their original pottery surfaces. VPhysics drives one at 360 units/s into the other, reports the contact and lets the carriage retract. The impact and the standing listener’s ears are both at height 66. All impact audio comes from the collision. The script starts no sound and schedules no echoes. The wall uses mounted PHX grey steel and the paving uses the gallery's [concrete scan](../maps/assets/README.md#finishes).

## How it works

The [map builder](../maps/showcase.py) places a networked horn, a MaxOfS2D pushbutton and a Hunter plate at each stop. The [gallery script](specter_glass/lua/autorun/specter_sound_gallery.lua) pairs them by name. Pressing **Use** moves the button and changes a physical lettered insert. The server owns the switch state, the sliding door and the travelling horn. A map cleanup resets the switches.

The [recording](../maps/assets/README.md#radio) is the original 22-second loop shipped with Specter 0.1.9. Each horn emits the same dry mono WAV on its own entity channel. The cue in the file loops it at sample zero. The game supplies position and movement. Specter's sound engine handles transmission, reflections, water and Doppler. There are no zone triggers or scripted changes in pitch.

The [rebuild instructions](../maps/README.md#building-the-signs) install the packed map and the matching Lua file together. GMod supplies the stock models. The recording and [surface textures](../maps/assets/README.md#finishes) are inside the map, so play needs no network download.
