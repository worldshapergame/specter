# Traced sound

Specter uses the renderer's scene, world scale and material IDs. The sound engine runs on the CPU. The listener supplies position, velocity, orientation and water state. A moving source supplies a dry clip, an emission time and a pose in metres and metres per second. Travel time is converted to samples at playback.

## See sound

Press **Numpad 8**, open **Sound**, leave **Traced sound** enabled and turn on **See sound**. This optional view starts off. The switch is saved with the other settings and applies immediately. For a test launch, `SPECTER_SEE_SOUND=on` overrides the menu. Leave **Frames → Specter presents** enabled. Both ordinary rendering and **Light → Screen-space paths → fast** use the same presentation pass.

### Direction streaks

See sound also shows the local direction of travel. Read each tapered streak from the fine tail toward its bright, pointed end. Colour still follows frequency. Stronger directional energy makes a streak longer and brighter. [The probe worker](src/volume.rs) reverses the receiver-to-emitter vector from the retarded-time and Doppler solve, uses the last leg from a diffraction edge and follows each reflected or scattered segment **after** it turns. It sums energy times direction using the same delayed spectra, crossover weights and path losses as the field. Direct and returning energy stay separate so one front can pass another at a wall. There is no added volume threshold.

[The presentation pass](../specter-present/src/sound.slang) lifts the visible depth back into the same world coordinates as the spectrogram. It places each mark on the local tangent plane using that surface's measured energy flow. The colour field still integrates the air between you and the surface. Air and open sky have no marks of their own. An extra depth check rejects centres hidden behind other geometry.

Centres are fixed to a world grid. Direct and returning samples alternate on diagonals. Each set starts at 0.5 m pitch and steps up by powers of two as distance increases, with a crossfade between levels. Strokes turn, shrink in perspective and foreshorten with the receiving surface. For head-on travel or near-normal incidence the stroke blends into a cross section. A bright centre with an outer rim means approaching the viewer or leaving the surface. A smaller hollow ring means receding or entering it. Balanced flux gives a dim point. The size follows directional energy.

A positive sample has a finite minimum size in its cell and at least 6.5% peak opacity before antialiasing and level blending. There is no positive energy cutoff. Sampling, grazing angles, thin geometry, depth accuracy and display quantisation still limit visibility. Marks are world-anchored, so a moving prop passes through the field. For measurement, `SPECTER_SOUND_LINES=off` retains just the colour field.

The [1366 × 768 Fast comparison](../../runs/play/echo-focus/surface/README.md) measured 78.99 FPS off, 77.41 with colour and 76.83 with the surface marks across six foreground windows. GPU time for the pass was 0.165 ms with colour and 0.235 ms including marks. The direction layer added 0.098 ms to average frame time including the additional field work. At the arch, the same broken Fast shadows appeared with See sound off. Use normal world lighting for full shadow coverage.

### World field

[Source transport](src/field.rs) runs with the view on or off. It uses the same scene triangles, collision hulls, metre scale, poses and source clocks as the sound engine. Geometric transport keeps long returns affordable. It estimates energy and delay through space, without solving interference at every wavelength.

Each active emitter sends 192 directions over the sphere outside a thin equatorial belt and 128 through the remaining 2.5% of the solid angle. The extra horizontal samples help resolve corridors and curved surfaces. Each leg retains its launch direction, time, length, solid angle, medium and pressure transfer. At a real surface the pressure in each material band is multiplied by the square root of one minus absorption. Air loss accumulates along the path. A repeatable Monte Carlo choice sends the surviving energy in the mirror direction or a cosine-weighted hemisphere. The material loss coefficient is a proxy for scattering probability because these surfaces have no measured scattering function. Diffuse arrivals and specular returns therefore use the same path queue, absorption, delay and receiver.

**No fixed reflection count.** A leg escapes or stops when pressure in all three material bands divided by distance in metres (minimum 1 m) reaches `1e-5` relative to a unit source at 1 m. This −100 dB transfer threshold is independent of clip volume. GMod supplies no calibrated headphone SPL. The display has no positive cutoff. Weak energy can still be masked by stronger components, limited angular sampling or display quantisation. Transport yields between 256-segment batches after about 4.5 ms of tracing per request. Unfinished branches stay queued.

The [scene](src/world.rs) treats open sky as a portal. A ray can enter the far scene, with expanded sky camera scale and offset, and escape without hitting a wall. It keeps its travel clock through the crossing. Direct paths use 343 m/s in the engine's air model and 1482 m/s in water, with segment corrections through boundaries and solids. The view uses these delays and has no animation speed.

### One propagation model

Every source uses the [same primary solver](src/physics.rs) and the same reflected path bank. The listener also gets exact first-order images where available, diffraction, local low-frequency pressure, material resonance and the binaural response. Later arrivals are gathered over a 1.25 m radius with a normalised radial weight. A beam contributes at most the solid angle subtended by the receiver. Ordinary 10 ms arrival bins retain combined energy, the strongest path's delay and an energy-weighted direction. First reflections within 2.5 ms of an existing first-order image are normally skipped. Where a curved wall sends many directions back at the same time, only the angular cell covered by the existing image is skipped.

#### Focused returns

The previous transport spread every reflected beam over an area proportional to distance squared. That is right for a flat mirror. It discarded energy at a focus even as many beams narrowed onto the same receiver. Small jumps in the normal of successive facets also accumulated into large misses, and a fixed time bin could split simultaneous arrivals or combine them with unrelated energy. The ear gathers the traced segments directly, independently of display probe spacing.

* [Surface fitting](src/world/curve.rs) checks the geometry on both sides of a narrow static vertical facet. It fits a quadratic through 13 heights and rejects discontinuities, material changes, broad flat walls and poor fits. It caches the result per face and side on the transport worker. Traced hit points, path lengths, surface losses and scattering still come from the scene. The fit only refines the specular tangent and estimates local curvature.
* [Beam propagation](src/field.rs) carries a signed horizontal width per launch radian J and its rate J′ along the equatorial fan. Over a distance x, J becomes J + xJ′. A specular bend changes J′ by −2κJ / cos(i), using the fitted curvature κ and incidence angle i. Vertical spreading continues with total distance. The finite receiver bounds both dimensions of the beam footprint at a focus. Ear and display probes use the same density. Scattering and out-of-plane bounces end the horizontal approximation. The original 320 rays, transport time slice and material loss remain in force.
* When the horizontal width is below half the planar estimate, the receiver groups paths of the same order within 0.25 ms of the first path in that group. It sums energy and uses the energy-weighted fractional delay. The anchor stays fixed. All delays come from segment travel time, with no scheduled replay. This corrects gently curved vertical reflectors. It does not reconstruct arbitrary three-dimensional curved surfaces or model phase interference.

The [installed build comparison](../../runs/play/echo-focus/release/README.md) uses four isolated ceramic strikes per build at the far focus. The number of consecutive returns at least 10 dB above the previous 38 ms rose from 9 to 16. Return 15 measured −70.8 dBFS and +35.1 dB over its tail. Return 17 reached only +6.4 dB. The measured mean interval was 492.904 ms against 492.893 ms expected at 343 m/s. Across the first 16, maximum absolute timing error was 0.135 ms or less in the recordings and 0.022 ms or less for the traced paths. The regular six-second clapper cycle overlaps the last repeats. Use RAM to stop the clapper just after a knock to hear its full tail.

[Air synthesis](src/flyby/synth.rs) finishes each pressure ramp at its exact target and clears subnormal oscillator residue. This keeps residual arithmetic near zero from being repeated by hundreds of live taps. The release run through the gallery, booth and open air measured 0.017 ms mean and 0.168 ms peak across 9,378 mix blocks, with no empty buffers. The small booth and open-air control retained their original direct and first-image times. Their median direct and 100–500 ms levels changed by at most 0.24 dB.

#### Material on walls and painted models

A wall could inherit a prediction from its texture image while a painted panel used its collision property. This even made polished steel in the gallery sound like stone. The [Source importer](../game-gmod/src/vmt.rs) carries the resolved material's `$surfaceprop` through patches and stores it per scene slot, independently of optical settings. The [entity adapter](../game-gmod/src/audio.lua) reads that same declaration when a whole-model override changes. If missing, it checks the physics object and the model bone. The [shared classifier](src/world.rs) resolves both property strings. A medium still takes precedence. An explicit but unrecognised solid gets the hard default. Static surfaces without a usable declaration keep their previous prediction.

In [11 repeated Material tool comparisons](../../runs/play/echo-focus/release/walls/comparisons.csv), every wall and plate agreed within 0.001 dB at the logged precision across all three transmission bands. GMod's separate native trace still disagrees on #21. The wall returns an empty property and the plate returns `carpet`. Specter resolves the wall's `cloth` declaration and the panel to Fabric. No map assets changed.

#### Source inputs

* Decoded clips supply original channel samples, pitch, starting phase and loop points. The mixer reads the same clip at each propagation delay.
* The air worker supplies dry pressure samples for both full and reduced voices. It timestamps a flexible-tip crack at emission. Travel delay, Doppler, spreading, material response, head shadow and returns come from the common propagation path. The overflow bed is already directional stereo and originates at the listener.
* The Windows render client preserves the game's original channels as the single direct arrival at the listener. It supplies pre-gain PCM from each active client to the field, folding odd and even channels to stereo and resampling to the 48 kHz spatial clock. The spatial mixer plays the returns. Judge that picture as the combined signal at the moving listener and its radiation into the scene. The original source positions and individual spectra are lost upstream. Native room effects baked into the game mix remain in the signal.

[Live input](src/live.rs) is a time-addressed PCM history tagged by owner, with one writer per lane. Up to eight simultaneous Windows render clients have about 21.8 s of usable history each. Air voices and the bed have about 2.69 s each. A recycled lane, a discontinuity or an exhausted history can lose older live returns even though the propagation queue has no order limit. Separate game clients have their own clocks. Their alignment uses the spatial write cursor, so the exact hardware offset of an independently buffered client is unknown.

### Frequency and colour

[Frequency analysis](src/spectrum.rs) packs the two real channels into one 2,048-point Hann-window FFT. Combining conjugate powers keeps opposite-phase stereo audible in the measurement. Power is normalised to the short local RMS and spread between 32 neighbouring centre frequencies. The first eight centres are spaced 23.4375 Hz apart. The remaining 24 span seven octaves up to 24 kHz. Actual resolution depends on source sample rate, pitch, window length and local energy. At 48 kHz the FFT spans 42.67 ms. The high bands are much wider than one FFT line.

The probe worker reuses spectra by emission time, at approximately 2.5 ms intervals for files and 5 ms for live PCM. For a fixed emitter, delay bin and receiver, all reflected rays sample the same spectrum. Sum their three linear energy transfers first and apply the 32 frequency weights once. This preserves the paths, travel times and total energy up to floating-point rounding. A changed row is combined again when used. Each probe retains 32 energy values during integration. The material data still provide three transfer bands. Their weights follow the mixer's two crossover filters. Direct propagation shifts the spectrum using its travel-time derivative. Late-path delay bins approximate moving returns. At the ear the display measures the actual post-limiter stereo PCM, adding the original direct Windows signal as energy.

Hue runs from low red through orange, green and blue to high violet. Opacity increases continuously with energy. Four equal-energy portions of the ordered spectrum contribute four colours in a stable 2 × 2 pixel footprint. The visual pass interpolates premultiplied colours and energy. Two simultaneous frequencies can occupy separate pixels, or separate parts of the scene if their origins differ. Closely spaced or weaker tones can blend. No pixel can encode all 32 independent amplitudes.

### Spatial resolution and timing

[Probes](src/volume.rs) run only with the view enabled. Each 21 × 21 × 11 tile contains 4,851 receivers. A 20 cm camera tile reaches down to the floor. Up to three 10 cm patches follow nearby distinct active source regions. Coarser 1 m and 5 m tiles cover the neighbourhood, plus an outer tile for the scene and scaled sky. The total is 19,404 to 33,957 probes. Origins snap to world coordinates. Moving one patch preserves other tiles. Direct transmission and edge queries progressively replace the ray-length estimate. Direct refinement and reflection baking each target about 2.5 ms per update across sources. Evaluating and colouring the result takes additional time.

[See sound](../specter-present/src/sound.slang) reprojects the finished depth guide with the active lens. The fullscreen pass chooses the finest applicable tile per sample, interpolates between receivers and blends tile margins. It samples the visible surface, two points along the intervening column and the exact receiver. Sky samples the column without a terminating surface. This gives per-pixel evaluation of a sampled field. It cannot resolve every thin occluder, all early ear-specific effects or the exact wave phase at each point. Refinement can trail a moving source or a camera cut.

The [endpoint](src/device.rs) reads the WASAPI playback position with its performance-counter timestamp, accounting for the initial silent packet. Padding is the fallback. The [presenter](../specter-present/src/sound_timing.rs) tracks successful Vulkan present IDs and waits for completion on a separate thread. It forecasts the time from paint to presentation and the frame interval. It samples the interval midpoint, bounded by the queued PCM horizon at the ear. The spatial worker forecasts the next presentation including the measured cost of recent solves. It reads known clips ahead and limits live contributions to available PCM. The newest queued scene replaces older jobs. Starting a new emitter invalidates an otherwise identical target time. The presenter selects the nearest of four completed spatial volumes and refreshes the ear cell directly from queued PCM when recording that frame. No audio is delayed to wait for graphics. Without present-wait support the estimate ends at queue submission. Even with it, these are software clocks. Panel response, individual scan lines, headphone electronics and the listener's perception are unmeasured.

### GMod measurements on Philipi's PC, 21 December 2026

Play Specter launched the singleplayer showcase at 1366 × 768 with frame generation and vertical sync off. The gallery was rebuilt by the map team during these checks. The positions and striker changed between versions. Keep their timings separate.

**Original 45.11 m path.** For the same gallery as the 132 ms report, the [first timing run](../../runs/play/field-sync/clock/timing.txt) still showed the first knock 37.54 ms late. Its adjacent frame completions were 127.42 and 169.06 ms. The [interval-midpoint run](../../runs/play/field-sync/matched/timing.txt) had five far-focus arrivals. The first PCM reached the device clock at 131.52 ms and the first frame containing it completed at 120.00 ms. Signed errors were −11.52, −18.42, −13.54, −12.08 and −9.69 ms. All were within one displayed interval. Negative means early. The [first two complete recordings](../../runs/play/field-sync/matched/README.md) had 3 and 8 distinct focal returns. One mix block took 1.058 ms. No active output buffer emptied.

**Updated 19.51 m path.** The [first tour after the map change](../../runs/play/field-sync/final-r1/README.md) used the game's physical RAM, pressed its switch off and on, and positioned the camera using the installed button and striker entities. A brush trace measured a 1663.97 unit semimajor axis and the focus offset was 384 units. All five [listening-focus measurements](../../runs/play/field-sync/final-r1/timing.txt) were within a frame. The first was 56.875 ms to audio and 79.500 ms to the displayed frame. Errors were +22.625, +18.979, +15.188, +11.167 and +13.083 ms. The source-focus strike was 8.604 ms early on screen. **The zero millisecond target was missed.** The first attack just missed the preceding frame's 55.60 ms sample. With 43.96 ms between those presentations, no frame completed at the 56.875 ms audio onset.

A wider [onset audit](../../runs/play/field-sync/final-r1/arrivals.csv) also found two footsteps 48.19 and 46.63 ms late and a tone 41.00 ms late, **all failures over one frame**. Refreshing the ear alone could leave new sources waiting behind an old volume. This led to the forecast and job replacement changes described above.

The [next run](../../runs/play/field-sync/interval/README.md) had one remaining [failure](../../runs/play/field-sync/interval/arrivals.csv). The underwater speaker started at sample 3,746,868. The receiver already included the attack on frame 15,888, but its spatial field did not yet include that source. Frame 15,896 had no field sample during publication of an active grid. Frame 15,904 was 65.04 ms late against a 39.71 ms interval. The old non-blocking read could discard a frame while the worker released a grid. The handoff now locks only to swap or select shared pointers. Memory release and solving stay outside the lock.

**Reading the measurements.** For a decoded clip the timing log associates the first nonzero primary sample in the spatial mixer with the first completed presentation that includes the emitter and has sampled its arrival. It does not measure a particular pixel with a camera. Probe time versus ear time is reported separately for all drawn frames. A volume can be early or late even if the attack was within one frame. Presentation wait and the device clock do not establish optical synchrony or exact alignment of a second Windows client.

There are two return counts. The first is a rise of at least 6 dB in stereo RMS in a predicted 38 ms focal window relative to the preceding window of the same length. The second requires a waveform correlation of at least 0.60, a rise of at least 3 dB, at least 55 ms separation and a delay within 3 ms of the measured ellipse's focal sequence. A distorted or filtered return can pass the first test alone. These counts overlap. A low dBFS peak in a recording may be inaudible at normal playback levels.

**Paired GMod tour, 7.92 m path.** The updated [server survey](../../runs/play/field-sync/installed/server.txt) put the listening focus at (−4156, −4256, 66) and the striker focus at (−4156, −4568, 66) in game units. The RAM switch stopped and restarted the physical striker during both visits. The [210 original frames and side-by-side pairs](../../runs/play/field-sync/installed/README.md) include both foci, the oval, the switch, timber fins, music, footsteps, pistol, pool, open sky, a roof, a fly-by, Windows PCM and test tones. The [upward rays](../../runs/play/field-sync/installed/analyze.txt) escaped under open sky, hit stone 3.962 m above the covered spot and crossed water 1.549 m above the submerged camera. The two visits have matching camera poses. Sunlight, weapon state and moving objects can differ.

* [All 2,618 presentations](../../runs/play/field-sync/installed/timing.txt) were confirmed. The first knock reached the endpoint at 23.125 ms and the screen at 29.375 ms. The five listening-focus errors were +6.250, +10.958, +8.562, +8.104 and +10.292 ms. The striker focus was 6.562 ms early. [All 27 clip attacks](../../runs/play/field-sync/installed/arrivals.csv) were within a frame, worst absolute error 17.521 ms. Across all drawn frames [77 of 2,461](../../runs/play/field-sync/installed/outliers.txt) had more than a frame between spatial and ear timestamps, worst 95.27 ms. This includes changes of view and startup.
* [Two recorded strikes](../../runs/play/field-sync/installed/focal-windows.csv) produced ten distinguishable focal rises apiece, starting 223.34 ms after direct and spaced about 492.88 ms apart. The first measured −53.25, −52.27, −58.87, −62.69, −68.27, −71.85, −74.88, −78.48, −81.84 and −84.55 dBFS against −37.51 dBFS direct. The second measured −49.36, −48.86, −55.48, −59.19, −64.82, −68.37, −71.40, −75.03, −78.36 and −81.23 dBFS against −33.87 dBFS direct. There were [5 and 6 strict focal matches](../../runs/play/field-sync/installed/returns.csv) respectively. At the striker focus the 0.94 s window held one strict focal return at 492.29 ms and −32.57 dB relative to direct. There were also matches outside the focal sequence. All peaks, levels and stereo WAVs are linked in the [recording index](../../runs/play/field-sync/installed/README.md).
* All 32 analysis bands dominated at least once in the [sweep](../../runs/play/field-sync/installed/bands.txt). The 44.1 kHz stimulus ended at 21,990 Hz. This tests the upper band, without claiming detection of a 24 kHz sine. One clip containing both 117.19 and 5,829.19 Hz produced separate peaks at −40.01 and −30.31 dBFS. The [chart](../../runs/play/field-sync/installed/measurement.png) shows measured receiver power. The [split test](../../runs/play/field-sync/installed/pairs/split.png) shows their different hues. Equal-position components can blend into one tint.
* [Frame comparison](../../runs/play/field-sync/installed/compare.txt) measured 28.970 FPS off and 28.989 on (+0.064%, −0.022 ms/frame). That small difference is within run variation. [Worker counters](../../runs/play/field-sync/installed/cost.txt) measured 1.207 ms/update for transport at 57.74 Hz and 10.732 ms/update for probes at 28.09 Hz during the continuous tour. That is 2.522 and 10.907 ms of asynchronous work per displayed frame, respectively. Peaks were 8.349 and 41.436 ms per update during that interval. One probe solve reached 52.459 ms across the entire session. These wall times overlap presentation. Upload preparation averaged 0.243 ms CPU excluding the mapped copy and command recording. The overlay averaged 0.158 ms GPU, peaking at 0.201 ms. Mixing averaged 0.059 ms and peaked at 0.724 ms. Across 36,338 blocks there were zero overruns above 1 ms, empty-buffer events or lost recording blocks. These counters do not exclude every audible fault.

**Focused retest on the same 7.92 m path.** A concurrent build [failed the launcher scene check](../../runs/play/field-sync/handoff/launch.txt) in gm_construct with See sound off. Subsequent builds passed it. The paired tour above used the scene-verified release before the final two performance changes. After the grid handoff change, the [first pool impact](../../runs/play/field-sync/release-confirmation/arrivals.csv) still **failed** at +62.562 ms against a 38.188 ms interval. The output sample was ready for frame 4528. A 41.15 ms solve already in progress lacked the new impact. The updated seven-tile solve took 44.21 ms and finished after frame 4536, so frame 4544 carried the impact. This prompted the consolidation of identical receiver and delay entries described above. The pool speaker itself was within one frame.

**Optimised release.** [The rebuilt DLL](../../runs/play/field-sync/merged/dll.txt) passed [Play Specter's scene check](../../runs/play/field-sync/merged/launch.txt). This targeted run repeated the gallery and underwater tests. The full tour, paired screenshots, spectral calibration, return levels and on/off FPS above are from the preceding build. No new FPS comparison was made on this shorter run.

* [Three RAM strikes](../../runs/play/field-sync/merged/timing.txt) on the 7.92 m path had signed residuals of +6.208, +10.896 and +6.500 ms. The first reached the endpoint at 23.125 ms and the display at 29.333 ms. The adjacent presentations completed at −11.375 and +65.688 ms from emission. A positive residual means a late image. No displayed frame coincided exactly with the PCM onset.
* [The onset audit](../../runs/play/field-sync/merged/arrivals.csv) retained 14 sources. The pool speaker was 14.729 ms early. Five underwater impacts were −10.812, −10.438, +26.083, −12.625 and −9.458 ms from their audio. **Four failures at switch-on** occurred together, 56.104 ms late against a 46.521 ms interval. Voices 3, 5, 6 and 8 were already playing when the view was enabled. Their first registered samples refer to activation of measurement. The first solve took 59.821 ms. [Frames 888 and 896](../../runs/play/field-sync/merged/present.csv) had no volume, so frame 904 was the first one that could show them. The 10 later onsets were within one frame. Across 665 drawn frames [8 spatial timestamps](../../runs/play/field-sync/merged/grid-age.csv) differed from the ear by more than one interval, worst 41.375 ms. The ear and the rest of space can still lag or lead each other.
* [Costs](../../runs/play/field-sync/merged/cost.txt) in the gallery and pool averaged 2.140 ms per transport update at 57.85 Hz and 12.082 ms per probe update at 26.00 Hz. Those equal 4.817 and 12.225 ms of asynchronous work per displayed frame. Across individual probe updates the 95th percentile fell from [43.61 ms](../../runs/play/field-sync/release-confirmation/cost.txt) to 24.38 ms. Upload preparation averaged 0.219 ms CPU. The overlay averaged 0.163 ms GPU and peaked at 0.189 ms. Mixing averaged 0.126 ms and peaked at 1.423 ms. Four of 5,376 blocks exceeded 1 ms. The empty and recording-loss counters were zero. [Recorded strike](../../runs/play/field-sync/merged/knock.wav) · [Pool recording](../../runs/play/field-sync/merged/pool.wav) · [Captured frames](../../runs/play/field-sync/merged/check.png)

## Playback and water-state repairs

### Effects breaking up during movement

The player can own a sound without being its emission point. The adapter now keeps an explicit [sound position](https://wiki.facepunch.com/gmod/Structures/EmitSoundInfo) fixed, including for a footstep with a player ID. Only attached emitters follow their owners. A sound attached to the local listener uses one pose and timestamp at both ends of the direct path. Previously, a server update and a predicted client update could describe different moments of the same movement. The mixer interpreted the changing separation as propagation delay and resampled the effect. Moving sources elsewhere still have physical delay and Doppler.

There was a second noise source. During fast travel the player, predicted view model and equipped item could all excite the air generators. The [old tracks](../../runs/play/audio-repair/motion-before/game.log) match the IDs in the [attachment log](../../runs/play/audio-repair/motion-before/attachments.txt). The motion adapter now excludes the player's rigid attachments and the sound follower no longer creates a fly-by for the listener. For an animated held item the acoustic worker subtracts the carrier's displacement over the same interval for air excitation. Articulation and rotation still generate sound. The propagation solver keeps the item's world trajectory.

### Surfacing

The [before run](../../runs/play/audio-repair/water-walk-before/server.txt) shows a repeating player ambience starting on immersion. GMod stopped its own playback internally during the [native comparison](../../runs/play/audio-repair/water-native/audio.stream-1.wav). Its [sound event hook](https://wiki.facepunch.com/gmod/GM:EntityEmitSound) supplied no matching stop to the captured voice. The loop had an infinite lifetime and could mask other sounds on dry land. A separate mismatch occurred when the view left the water with the player's eyes still submerged. The listener previously followed the body in Think and could cache a stationary water sample for 70 ms.

The client samples the first [rendered view](https://wiki.facepunch.com/gmod/GM:RenderScene) of each frame, falling back to the eyes if rendering stops. [Point contents](https://wiki.facepunch.com/gmod/util.PointContents) checks world water. An entity-only water trace tests [StartSolid](https://wiki.facepunch.com/gmod/Structures/TraceResult) at the same point. A ray striking a pool lip or feet still in water cannot hold the listener underwater. The state drives propagation speed, boundary transmission, binaural response and room paths. On a crossing the worker requests a fresh response immediately. The mixer clears the previous medium's delay taps, band filters and reverb. The render stream clears its reflections and leaves the game's direct signal and DSP settings alone.

The adapter identifies a possible submerged ambience by an attached player, a static channel and immersion when emitted. The clip must actually loop. Surfacing the owner retires that loop even without a stop event. A dry camera silences it while the owner remains submerged, so moving the view back underwater can resume it. A swim stroke on the same channel cannot replace this ambience. This is a lifetime inference. An add-on that starts unrelated looping ambience with those same properties underwater would receive the same treatment. Ordinary effects, music streams and independent world loops keep their own transport. There is no global stop and no list of water asset names or map volumes.

### Real playback checks on 21 December 2026

Play Specter.bat launched singleplayer on `specter_showcase`. The original installed image had SHA-256 prefix `e5b2d62724b2`. The water baseline already included the movement repair. The final [movement](../../runs/play/audio-repair/motion-final/dll.txt), [effects](../../runs/play/audio-repair/effects-final/dll.txt) and [water](../../runs/play/audio-repair/water-confirm/dll.txt) runs all loaded `5cfebdafc3b6`. The first scene check timed out and its fallback was excluded. Recordings here are digital outputs before the Windows device and speakers.

[Play all five comparisons](../../runs/play/audio-repair/comparison.wav) with the [cue sheet](../../runs/play/audio-repair/comparison.txt). Each pair plays the earlier result first, with no loudness normalization. [Measurements](../../runs/play/audio-repair/metrics.txt) include the per-run hashes and buffer counts.

| Check | Earlier result | Repaired result |
| --- | --- | --- |
| Stock button while travelling at 38.1 m/s, correlation with the first 220 ms of the source after time alignment | [0.186 left, 0.190 right](../../runs/play/audio-repair/motion-before/moving-button.wav) | [0.999 in both ears](../../runs/play/audio-repair/motion-final/moving-button.wav) |
| Moving test tones at 997 and 5401 Hz, power within 10 Hz of each tone relative to everything else over 275 ms | [0.8 dB](../../runs/play/audio-repair/motion-before/flying-tone.wav) | [34.0 dB](../../runs/play/audio-repair/motion-final/flying-tone.wav), stationary 34.6 dB |
| Same movement without an effect, before WAV quantization | [−32.9 dBFS RMS](../../runs/play/audio-repair/motion-before/wind-only.wav) | [−98.8 dBFS RMS](../../runs/play/audio-repair/motion-final/wind-only.wav) |
| Camera raised with the body still immersed, background after the marker | [−28.6 dBFS](../../runs/play/audio-repair/water-walk-before/edge-02.wav) | [−67.0 dBFS](../../runs/play/audio-repair/water-confirm/edge-02.wav) |
| Quiet deck, one second beginning two seconds after the final marker | [−29.3 dBFS RMS](../../runs/play/audio-repair/water-walk-before/quiet-deck.wav) | [Below the 16-bit noise floor](../../runs/play/audio-repair/water-confirm/quiet-deck.wav), zero active voices |

The [movement log](../../runs/play/audio-repair/motion-final/game.log) shows one fly-by, the [physics ball at 30.48 m/s](../../runs/play/audio-repair/motion-final/pass.wav). The effects run captured [pistol fire while moving](../../runs/play/audio-repair/effects-final/moving-shot.wav), [footsteps](../../runs/play/audio-repair/effects-final/walk.wav), [server audio](../../runs/play/audio-repair/effects-final/server.wav), [UI audio](../../runs/play/audio-repair/effects-final/ui-render.wav) and [speech from the render stream](../../runs/play/audio-repair/effects-final/voice-render.wav). The spatial endpoint used stereo 48 kHz with 1,440 frames queued. The game negotiated four-channel and stereo float streams at 48 kHz. A 44.1 kHz stereo test kept 721 Hz on the left and 1763 Hz on the right. All three final recordings had continuous sample indices and finite values. No empty buffers or lost recording blocks were reported.

[All 14 crossings](../../runs/play/audio-repair/water-confirm/crossings.txt) matched the rendered view. The camera rose and dipped independently in the central pool. The player swam up the gallery [stairs](../../runs/play/audio-repair/water-confirm/stair.png), surfaced while still waist-deep, then [walked over the lip](../../runs/play/audio-repair/water-confirm/water.txt#L109-L111) onto the [dry deck](../../runs/play/audio-repair/water-confirm/deck.png). The [exit recording](../../runs/play/audio-repair/water-confirm/edge-06.wav) includes a second on either side. The other test positions used controlled relocation to check the west and east pools, sea, elevated water and both shallow sections. The two shallow sections left the camera dry. Each transition has a numbered stereo WAV next to the log. This run covered the eight water brushes in that map. Other maps and add-on volumes were not individually tested.

| Release run | Game audio updates, mean | Active mix, mean | Active mix, peak |
| --- | ---: | ---: | ---: |
| Fast travel and ball | 123 µs | 16 µs | 136 µs |
| Effects and weapon fire | 146 µs | 22 µs | 481 µs |
| Water route | 143 µs | 18 µs | 175 µs |

The game column includes listener, source-follow and fly-by collection work per listener update. Sound dispatch is counted separately. The recording runs exceeded the 100 µs game-thread target. Every measured spatial mix block stayed below 1 ms. These are diagnostics with scripted movement, logging and recording enabled. They do not measure FPS impact.

## Air fly-bys

The motion input is independent of sample capture. `flyby::observe` takes a stable body ID and generation, time in seconds, centre and velocity in SI units, sorted full extents and their world axes, angular velocity in radians per second, material and optional collision volume fraction, blade count, bend and taper. The adapter sends one motion per body. The engine can also follow the owner of a playing source. A body with neither an observable trajectory nor a moving sound owner cannot be recovered from stereo PCM. In particular a hitscan ray has no flight time.

The GMod adapter reads [physics material](https://wiki.facepunch.com/gmod/PhysObj:GetMaterial), bone surface properties, oriented collision bounds and the physics transform. The local server supplies singleplayer motion. A remote game exposes only the client's replicated data. No model or weapon name selects a sound. Unknown surfaces use a moderately stiff material. A missing size uses bounding diameter when available, otherwise a logged 0.30 m box. A strip with known length and width but missing thickness uses a provisional thickness of one tenth of the width. A single rigid bounding box cannot measure taper or prove a flexible tip crossed the speed of sound.

For crowds of kinematic bodies the adapter reads client transforms from Source's [IClientRenderable](https://github.com/ValveSoftware/source-sdk-2013/blob/master/src/public/iclientrenderable.h) during the client tick. The adapter allocates reusable pages of 128 poses when it starts. Existing hulls expose motion when sleeping props start to move. The adapter can use an equipped item's animated root if its world bone is available. A first-person effect animated entirely in screen space has no recoverable physical trajectory.

The acoustic worker keeps five timestamped positions, rejects discontinuities and uses measured displacements when the game reports no velocity. Speed includes rotational motion of the extremity. Air noise starts at 8 m/s. A submerged emitter produces no air disturbance. The minimum separation uses the closest point of the relative velocity segment, including the listener's motion and both endpoints.

The adapter watches newly created bodies, refreshes active ones in batches and polls dormant entries on a rolling basis. A gesture wakes held-object tracking. A fast movement that starts and ends entirely between observations can escape detection, especially for dormant small objects outside the nearby hull set. A client cannot recover motion the server never replicates. The current outline reader accepts a single chain of up to 16 child links, with successive forward axes and a narrowing cross section. A skinned mesh with only one rigid collision box does not provide those measurements.

### Aerodynamic source

For a compact body in subsonic flow, [Curle's extension of Lighthill's analogy](https://doi.org/10.1098/rspa.1955.0191) motivates dipole sound power proportional to ρ U⁶ A / c³. Converting intensity to pressure gives a source amplitude proportional to U³ √A. A single mix scale sets level. The output is digital full scale, with no SPL calibration. A [procedural aerodynamic sound model](https://joshreiss.github.io/documents/2018/19708.pdf) motivates combining a shedding tone and filtered stochastic components. The reference cylinder uses a Strouhal number of 0.2, so the shedding frequency is 0.2 U / D. The fixed coefficient for other sections is an approximation. The two bands represent the turbulent wake and [edge noise](https://ntrs.nasa.gov/citations/19890016302).

Cross-flow dimensions come from orientation and the projected extents. A round body uses a quieter narrow component. A long rod exposes a small transverse dimension and a higher tone. A plate sweeps more area broadside and exposes an edge side-on. A box has the strongest low-frequency wake. A low fill fraction can split an irregular body's wake into nearby components. A spinning flat body uses the [blade passage frequency](https://ntrs.nasa.gov/citations/19930081979) and two harmonics only when a blade count is available. The adapter samples collision on a circle around the spin axis. A single solid disc collider can hide the blades. The procedure reads no mesh. The relative shape weights are listening parameters.

Specter solves the retarded source position for each control block at 200 Hz. With the direction n pointing from the listener to that position, the pitch multiplier is (c + n · v_listener) / (c + n · v_source). The carrier step and received amplitude ramp at sample rate. Pressure falls with range, limited within 0.4 m. The existing output limiter still bounds the sum. A source inside a game event can have its own authored whoosh. Specter can't identify and remove an arbitrary baked-in effect from PCM.

### Thin bodies

* A stiff strip uses the [Euler–Bernoulli beam modes](https://pages.hmc.edu/spjut/NewE80/PDFs/DynamBeamAnalyticalModes.pdf). For a free rectangular bar the frequencies are β² t √(E / (12 ρ)) / (2π L²). A change in aerodynamic loading excites three partials, whose amplitudes decay as exp(−π f η t). Elasticity, density and loss are representative bulk values. A surface identified only as metal uses steel. Support conditions, actual alloy and heat treatment are unknown.
* For articulated lengths, successive links supply local directions, arc length and end widths. Inspired by [Goriely and McMillen's analysis](https://doi.org/10.1103/PhysRevLett.88.244301), the reduced model assumes an exponential diameter taper and a travelling wave. A constant kinetic energy per unit length gives speed inversely proportional to diameter, with an effective loss per metre. The crossing time integrates inverse speed out to Mach 1. Only a bending, tapering, eligible line with a predicted supersonic tip emits a short bipolar pressure pulse. Its estimated arrival includes propagation time. A slow swing and a uniform rope produce a swish. The estimate cannot establish the exact tip trajectory of a real whip.

### Flight measurements

Local singleplayer runs used [Play Specter.bat](../../../Play%20Specter.bat) and the existing showcase. Each run checked the installed DLL hash. Temporary test entities were created in the running game. The test scripts alone select stock models and set up paths. The dry numerical tests use real server entities with specified collision dimensions and surface properties. They establish the engine's behavior under controlled conditions. They do not measure the acoustic constants of a particular manufactured blade.

| Run under `runs/play/flyby` | Evidence |
|---|---|
| `phase1` | A thrown PHX ball travelled at 30.48 m/s and passed 1.524 m from the listener. Only motion was logged. |
| `phase1b-test` | For a 1 m × 60.96 mm × 6.35 mm steel strip, predicted 32.95, 614.06, 1,922.12 Hz and measured 32.9, 614.3, 1,921.9 Hz before Doppler. Seven linked props, 12:1 taper and a base speed of 44.71 m/s gave a **modelled** 424.30 m/s tip and one crack. A slow swing and a uniform rope gave none. The initial cleaver had no usable physics body. The stock saw blade replaced it in later tests. |
| `phase2-pass` | [Doppler plot](../../runs/play/flyby/phase2-pass/doppler.png). Two physical spheres with 25.4 mm collision diameter at 1.524 m. At ±0.32 s, 15.24 m/s predicted 125.3 → 115.1 Hz and measured 125.25 → 115.25 Hz. At 30.48 m/s predicted 263.1 → 220.6 Hz and measured 263.25 → 220.50 Hz. The centre windows were −79.2 and −62.1 dBFS. The slower pass's smoothed maximum was about 20 ms early. |
| `phase3-data` | [Shape spectrograms](../../runs/play/flyby/phase3-data/spectra.png). A small projectile proxy, thin rod, PHX ball, Hunter plate, saw blade, wooden crate and bicycle crossed the same nominal line at 30.48 m/s. The spinning PHX propeller added 68.33 m/s of rim speed. The first blade count was inconclusive. The real crossbow expended one bolt, tracked at 88.9 m/s. The continuous endpoint file contains 2,437,920 stereo sample frames. |

The five material passes in [phase4](../../runs/play/flyby/phase4/spectra.png) used identical 1 m strips, velocity 30.48 m/s, miss 1.524 m. Near-pass RMS over the same 140 ms window was −46.5 dBFS for metal, −56.8 for wood, −59.4 for plastic, −49.8 for glass and −62.9 for fabric (the game's carpet surface). These are digital mix measurements, not sound pressure levels in a room. The material model uses √(Eρ) as a stiffness and density proxy, then loss controls coherence, edge bandwidth and modal decay. Coupling weights are estimates. The measured shedding frequency remains geometry-driven.

The repeat propeller test resolved three collision lobes around the [physics mass centre](https://wiki.facepunch.com/gmod/PhysObj:GetMassCenter). At 2,900°/s, 3 × 2,900 / 360 = 24.17 Hz before Doppler. The [bolt model bounds](https://wiki.facepunch.com/gmod/Entity:GetModelBounds) exposed a 0.563 m long body inside a nominal 0.051 m cubic projectile hit box. Its surface was unavailable and the material used the fallback.

### Direction, propagation and limits

A separate worker generates dry mono pressure in blocks of 240 samples at 48 kHz. The [common solver](#one-propagation-model) handles all ranked voices. It excludes the moving object's own collision proxy on the primary path. The first eight ranked fly-bys qualify for individual early image sources. All can contribute to the longer traced response.

The direct binaural path uses the shared spherical head and elevation gains from [MIT compact KEMAR measurements](https://sound.media.mit.edu/resources/KEMAR.html) by Bill Gardner and Keith Martin, MIT Media Lab, 1994. The table uses frontal RMS pressure relative to zero elevation in 125–1250 Hz, 1250–5200 Hz and 5200–12500 Hz, every 10° from −40° to 90°. This is a general approximation. A finite bipolar pulse approximates the tip shock. Absolute impulse level depends on geometry and pressure data the adapter may lack.

The following phase checks predate the unified field path.

[Phase 5 stereo plot](../../runs/play/flyby/phase5/stereo.png) and the [overhead WAV](../../runs/play/flyby/phase5/above.wav) show two lateral directions and two heights. Left-to-right changed from a 29-sample left lead to a 28-sample right lead. The opposite pass reversed them. At closest overhead, the path was 89.97°, with a channel difference of 0.12 dB and a delay crossing 5 ms from the predicted arrival. The 1.524 m and 6.096 m overhead passes measured −52.4 and −63.7 dBFS over the centre window. Very close passes are limited, including the 0.254 m run. Individual noise maxima need not coincide with the geometric minimum.

Under Sound, **Air fly-bys** (`SPECTER_FLYBY`) controls the effect independently of the original audio. **Individual fly-bys** (`SPECTER_FLYBY_CAP`, 1–64, default 64) sets the individual voice budget. The main thread posts observations. The acoustic worker ranks up to 512 tracked bodies by estimated pressure, separation and time to the nearest point. Each 2 s synthesis window can continue with fresh observations. Stale air contributions fade. Slots preserve oscillator and filter state across rank changes. The first 32 have two noise bands and up to three oscillators. The next 32 use one noise band and one oscillator. Remaining pressure energies are summed into a shared directional broadband bed. A missed render deadline first reduces detailed voices, then lowers the individual budget to 24 for repeated misses. The endpoint reads dry pressure through the shared primary and reflected taps before limiting. The stats counters distinguish late synthesis, queue losses, mix blocks over 1 ms, and empty device buffers.

### Measuring the fly-by budget

The comparison uses a fixed viewpoint on the showcase map with frame generation off and the rest of Specter's audio on in both runs. Stock props with narrow metal box colliders move around the player at 25.4 m/s in groups of 32, 64 and 128. Each group lasts nine seconds. These are simultaneous moving sources, not a simultaneous burst of 128 newly decoded files. The game reports frame intervals from PostRender. The timing window runs from 1.5 to 8.8 seconds into each group. Game and audio counters use the two-second log intervals inside each group. Startup and scene changes are reported separately.

Game time includes the listener, native transforms, hull collection, server motion and timed sound callbacks per listener update. The separate motion counter covers just the motion hook. The worker counter times synthesis in 240-frame blocks. The endpoint mixer has a separate counter for active output blocks. Empty active buffers and missed software deadlines can be measured here. Speaker hardware and perception cannot. No frame-rate change in a single pair of runs establishes a guarantee for other hardware or scenes.

[Listening comparison of shapes](../../runs/play/flyby/phase3-data/recording.wav) · [Stock propeller pass](../../runs/play/flyby/phase3-data/pass.png) · [Five materials](../../runs/play/flyby/phase4/recording.wav) · [Two directions and overhead](../../runs/play/flyby/phase5/recording.wav)

#### Play PC, 21 December 2026

[Fly-bys enabled](../../runs/play/flyby/proof-on/game.log) and [disabled](../../runs/play/flyby/proof-off/game.log) used the same release with SHA-256 `e5b2d62724b266e93cd4bee8a990d37807832cb5be6de7406eaed63a5dca34b5`. The console confirmed focus and game volume 1 for each group. [Frame times with fly-bys](../../runs/play/flyby/proof-on/frames.txt) and [without](../../runs/play/flyby/proof-off/frames.txt) are local evidence. Frame generation was disabled. The small positive FPS differences are within normal run variation.

| Objects | Full / reduced / shared | FPS off → on | Game mean / peak (ms) | Mix mean / peak (ms) | Synthesis mean / peak (ms) | µs per rendered voice |
|---:|---|---:|---:|---:|---:|---:|
| 32 | 32 / 0 / 0 | 29.90 → 30.10 | 0.0785 / 0.446 | 0.0090 / 0.207 | 0.0716 / 0.764 | 2.24 |
| 64 | 32 / 32 / 0 | 29.90 → 30.11 | 0.0729 / 0.190 | 0.0083 / 0.052 | 0.0940 / 0.364 | 1.47 |
| 128 | 32 / 32 / 64 | 29.44 → 29.55 | 0.0993 / 0.487 | 0.0090 / 0.101 | 0.0957 / 0.390 | 1.47 |

Every steady reporting interval counted all requested objects. With 128 objects the worker emitted 65 contributions per block, including one shared return for the extra 64. No missed queue submissions, late worker blocks, empty active output buffers or mix blocks over 1 ms were logged during the enabled stress run. The whole run including loading and spawning peaked at 1.355 ms for the game thread audio work. The endpoint peak was 0.207 ms. With fly-bys disabled the corresponding whole-run peaks were 0.628 and 0.945 ms.

The server motion hook alone averaged 20.11, 15.75 and 28.75 µs per listener update. Combined game audio with fly-bys disabled averaged 48.45, 46.51 and 54.28 µs. The game counter truncates each timed update to whole microseconds, so the 128-object result has no reliable margin below 0.1 ms. The full-detail synthesis cost of 2.24 µs per voice per block exceeds the 1.5 µs estimate. The two mixed-detail cases met that estimate. These numbers include no cost for loading the optional showcase station.

#### Listening evidence from the installed release

The [48 kHz stereo recording](../../runs/play/flyby/proof-pass/recording.wav) has 2,316,480 consecutive sample frames (48.26 s). The [22.5-second listening copy](../../runs/play/flyby/proof-pass/listen.wav) raises gain equally within each comparison group. See the [cue sheet and original excerpts](../../runs/play/flyby/proof-pass/listen.md). Start with low headphone volume. The left-to-right, reverse and overhead passes start at 0, 2.5 and 5 seconds. The metal and plastic strips start at 7.5 and 10 seconds, then slow taper, fast taper and straight rope at 12.5, 15 and 17.5 seconds. The propeller starts at 20 seconds.

The [flexible-body waveform](../../runs/play/flyby/proof-pass/flex.png) shows one sharp bipolar pulse from the fast taper. The predicted arrival was 81 ms after the first fast observation. The largest sample was two samples (0.042 ms) later. The slow taper and uniform line produced no shock. This checks event timing against the model. There is no physical recording of a real whip for calibration.

The [flight log](../../runs/play/flyby/proof-pass/game.log) and [body log](../../runs/play/flyby/proof-pass/bodies.txt) include a [three-bladed propeller](../../runs/play/flyby/proof-pass/pass.png), an [actual crossbow shot](../../runs/play/flyby/proof-pass/weapon.wav) and a [grenade throw](../../runs/play/flyby/proof-pass/grenade.wav). The bolt travelled at 88.90 m/s and the grenade started at 30.34 m/s. Both used the fallback material. The weapon clips include normal in-game effects. All probe scripts were temporary, and the station was absent during the tests.

### Future showcase station

Coordinate with the map owner before building. Reserve the strip south of the moving loudspeaker at y = −2800. Place the listening mark near (0, −3090, 0), facing south, and an east–west pass line from x = −760 to +760 near y = −3220. Keep the overhead pass directly over the mark. Check clearance against the current gallery and the south wall at y = −3536 before authoring. Use separate physical button panels with signs reading **Same path, different shapes**, **Same shape, different materials**, **Slow bend / fast bend** and **Across / overhead**. Mount the stock PHX ball and propeller, wooden crate, saw blade and Hunter plates on a display rack. Link narrow sections for the taper demonstration. Playback must be generated by their motion. Capture the marked listening position, the closest approach from the side, synchronized stereo WAVs, and matching track and timing logs. This station is deferred.

## Capture and playback

There are two ways into the same room model. An emission has one direct playback route.

| Input | Where Specter takes it | What is available |
|---|---|---|
| An event with a known position, validated clip and free voice | Before the game's mixer, in the emitting realm | Individual propagation from that position, including motion, barriers and water |
| Other sounds rendered by the game process | In the negotiated Windows render buffer, before playback | The game's existing channel placement and timing, level control, listener-relative early reflections and diffuse room response |
| Audio outside a wrapped stream | No replacement | Original playback, if the game can play it |

### Individual sounds

The adapter reads position, channel, pitch, volume, [sound time](https://wiki.facepunch.com/gmod/Structures/EmitSoundInfo) and [control flags](https://wiki.facepunch.com/gmod/Enums/SND) from [EntityEmitSound](https://wiki.facepunch.com/gmod/GM:EntityEmitSound). A server-only emission can skip the client callback. In singleplayer, the local server can use the same event adapter and mixer as the client. Only the client publishes the listener and nearby solids. Creation, removal, large listener displacements and a periodic timer trigger membership updates. Bounds and surface checks run in small batches. Client poses update with the listener and only changed boxes are sent. The server bridge stays inactive on multiplayer servers. A remote server needs no changes.

An event is suppressed only after a successful reservation and enqueue. The worker never starts a voice on an asynchronous cache completion. A miss, a full queue, a special game-controlled stream or a loop without an owner keeps its original transport. Stop, pitch and volume controls still reach the game for any voices it owns. The adapter uses event metadata and file headers without lists of specific maps, sound files or weapons.

The individual path preserves stereo channels, supports 8/16/24/32-bit PCM, 32/64-bit float and extensible WAV, and reads cue and forward sample loops. Symphonia decodes MP3, Vorbis, FLAC and ADPCM. A map worker prepares a 32 MiB bank of loose and map effects and opens the game's sound archives. On a first request for mapped integer PCM, the adapter checks the layout and loop range and retains the mapping. The path worker converts the samples before rendering. Mapped floating-point and compressed data need a complete decode and validation on a background thread before a later request can use the result. The archive cache holds 64 MiB. Individual clips are limited to 4 MiB encoded and 30 seconds or 2,097,152 frames, whichever comes first.

The game supplies the live Windows path for uncached, over-budget or otherwise unavailable sources. That path has no file size, pitch, loop or duration limit. If a game rejects an asset before producing any samples and the event adapter has no decoded copy, Windows has nothing to intercept.

A worker prepares up to 128 voices. An event-driven WASAPI stream renders stereo at 48 kHz, in blocks of at most 256 frames, with a preallocated queue between them. The air model uses 343 m/s. A moving source is evaluated at emission time. Each interpolated delay line reads the clip at arrival time minus travel time. The rate at which that read position changes produces Doppler.

### Windows render path

At the first D3D call, the audio thread opens Specter's own output first. It then observes successful WASAPI stream initializations and wraps [IAudioRenderClient](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-getservice) services on that Windows implementation. This code has no game dependency. A matching [GetBuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiorenderclient-getbuffer) and [ReleaseBuffer](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudiorenderclient-releasebuffer) pair bounds each operation. Specter edits the written frames once, in place, on the game's sample clock. It does not duplicate them onto the spatial endpoint, sample a microphone or record system-wide output.

The original direct channels already contain game volume and panning. A [live field source](#one-propagation-model) at the ear carries each stream. Only the returns are added on the spatial endpoint. Before a listener is available or while paused, only level control applies.

The wrapper accepts interleaved integer and floating PCM, including extensible formats, at 8 to 384 kHz with 1 to 32 channels. Streams already open before installation, another process or a different audio backend, encoded passthrough, unknown formats and a missing Specter endpoint can bypass processing. Silence flags and failed requests pass through. The scope is the game process using this WASAPI implementation. It cannot cover every possible Windows audio driver.

## Geometry

A background builder indexes the static world triangles in metres. Sky openings connect to the scaled far scene. Held geometry and additive effects are omitted. Nearby moving solids contribute oriented boxes. Crossings of opposite faces estimate a solid path length. Thin or unmatched faces use an estimated sheet thickness. Specter samples the model's existing material classification on the GPU cache readback, including on a cache hit. Unknown classes use an estimate from the surface properties. Pressure transmission uses areal mass, angle of incidence, damping and propagation speed in three frequency bands. Densities, speeds, unknown wall assemblies and hidden cavities are estimates.

## Mirrors for sound

Listener probes group nearby faces into candidate reflection planes. Each source is mirrored across a plane, including its velocity. A path is kept only when both segments are clear and the reflection point is on an actual face. Its distance sets both arrival time and spreading loss. The [source transport](#world-field) carries both scattered and specular returns. Outdoor rays can escape. The room decay estimate remains available for diagnostics.

## Low frequencies, water and the ears

A local 49 by 49 pressure grid (0.38 m spacing) solves a horizontal slice of the wave equation with a Courant number of 0.68. Triangle and moving hull intersections disconnect grid edges, material loss damps boundaries and the outer cells absorb outgoing energy. By reciprocity a single listener impulse estimates excess travel time and early low-frequency energy at nearby blocked sources. The field is compared with the unobstructed response of the same grid. The worker reuses the result between changes. Higher frequencies use a geometric search for a clear path around the obstructing surface with Fresnel path-difference loss. This is a local approximation, especially at stairs and openings above or below ear level.

Water segments propagate at 1482 m/s. Crossing an air-water boundary uses the acoustic impedance ratio. A surface reflection from below inverts the pressure. The model assumes straight transmission segments and does not resolve water surface waves. A damped resonator in a transmitted path uses the lowest plate bending mode for objects with known dimensions, or the longitudinal thickness resonance for a slab. This does not model every mechanical connection across a building.

The headphone path estimates the ear time difference with the tangent and arc around a head of radius 8.75 cm. The acoustic shadow varies by frequency and direction. It is an analytic head model, without individualized pinna measurements.

## Timing and limits

A clock tied to the endpoint interpolates pose timestamps between audio packets. A new voice retains its onset if the acoustic worker publishes its first path late. Motion changes the sample read time on the direct path and each early reflection. The mixer filters residual position error over 35 ms. The device thread registers with the Windows audio scheduler and uses a fixed-point sample phase inside uninterrupted blocks.

Every admitted voice retains its direct transmission, motion, ear processing and diffuse contribution. All decoded voices can receive the source-based returns. Up to 20 sources at a time also get individual early image reflections, ranked by clip energy, requested level and distance. Nearby moving objects use up to 128 oriented collision boxes. The horizontal wave field is updated at most ten times per second, independently of listener and path updates.

## Controls

In the Sound section of the Specter menu, **Traced sound** enables both paths. Sound level adjusts relative to the game's volume. Reflections and reverb, Diffraction and Binaural hearing can each be disabled. Path updates select a target of 30 to 60 updates per second. The defaults enable all effects and target 60 Hz.

From the repository root with the Play copy closed, build the release and install the two optional event bridges. Play Specter.bat installs the checked graphics DLL and refreshes the client module. Both modules check the v2 entry point before using the loaded DLL.

```powershell
cargo build --release -p capture-d3d9 -p gmod-audio -p specter-core --lib --bins
python crates/gmod-audio/install.py testbed/Play/GarrysMod
```

Set `SPECTER_AUDIO_STATS=1` for two-second timing counters. `SPECTER_AUDIO=off` bypasses startup for a native comparison. For controlled tests only, set `SPECTER_AUDIO_RECORD` to an output file. The named file contains the spatial endpoint. Sibling `.stream-N.raw` files contain the first two channels of each processed game stream, at its own rate, omitting packets flagged silent. Each file contains consecutive little-endian blocks of a u64 sample index, a u32 frame count and that many stereo f32 pairs. Use the individual clocks when comparing recordings.

## Sound gallery

Launch Play Specter.bat and load **specter_showcase**. Keep **Traced sound** enabled in the Sound menu (numpad 8). From spawn, step forward past the time controls, turn right and follow the brick walkway south through both speaker arches. The original open-ended hall is still alongside the walk. The listening stations are in the new courtyard beyond it. The [numbered tour](../../tools/maps/README.md) marks the original hall, path and arches at 25–27. Signs 28–36 guide you through the courtyard. All directions are mounted on the map.

| Where to go from the second arch | What to try |
|---|---|
| Right, to the far end of the brick walk | Walk into the 36 m concrete hall, wait for a strike and listen to its tail. Step into the carpeted booth next door for the same recording. |
| Back along the walk, on the stripes in front of each panel | Compare the same impact behind the steel and wood sheets. Both have a 1/8-inch active section. Stand the same distance from each. |
| The door next to the wood | Press **Use** (normally E) close to the doorway. Stay in place for one pulse with it closed and one with it open. Press again to close, clear of the threshold. |
| The circular steel blade on the small pier | Hit it with the crowbar or shoot it. **Use** while looking at it also taps it. |
| Straight ahead across the courtyard | Stand near the middle of the striped line under the long rail. The speaker travels in both directions. Its input recording plays at fixed pitch. |
| Left, down the tiled steps | Listen at the waterline and then dive towards the speakers on the far wall. Return up the same steps. |

The [map builder](../../tools/maps/showcase.py) places the architecture and mounted game assets. The [gallery script](../../tools/gmod/specter_glass/lua/autorun/specter_sound_gallery.lua) operates the exhibits and emits regular positional game sounds. Only the local listener's nearby station repeats. The door physically slides, and the engine uses the moving hull. The fabric liners, panels and disc have physical materials. No station changes mixer parameters, pitch or reverb. The disc resonance is an estimate based on its bounding dimensions.

Run `python tools/maps/showcase.py --reuse-materials --compile --install testbed/Play/GarrysMod` from the repository root to rebuild the map and copy its script to Play. See the [sign build requirements](../../tools/maps/README.md#building-the-signs). Omit `--reuse-materials` on a clean build without the original optical exhibit materials. The gallery uses stock finishes, props and sounds, plus the same water as the existing pool.

### In-game checks on 21 December 2026

Two singleplayer runs through Play Specter.bat used the release DLL. A temporary tour moved the player between stations. It exercised the entrance and open doorway with walking input, toggled Use, fired a bullet and swung the crowbar. Screenshots came from the game at 1366 x 768. The measurements below use the logged path solver and the stereo stream captured before device playback.

| Check | Result |
|---|---|
| Rooms | Mid-band decay estimates of 2.22 to 2.33 s in the hall and 0.46 s in the booth. The first hall strike had a reflected path arriving 195 ms after emission. |
| Matched wall positions | With the final sheets, the recorded peaks were -36.9 dBFS through steel and -15.8 dBFS through wood. The computed 1 kHz direct path differed by 22.2 dB. |
| Door | One strongly attenuated path when closed, four clear and reflected paths when open, and one attenuated path after closing. The player walked through the open doorway. |
| Travelling speaker | A component near 598 Hz in the input measured about 646 Hz on approach and 560 Hz on departure near the middle of the rail. |
| Pool | A 158-unit underwater route (4.01 m) took 2.71 ms. The listener reported fully submerged. |
| Steel disc | The model calculated a 192 Hz mode for both bullet and crowbar hits. |

The first run used the original thick panel bounds. The second used matching thin sheets with both impulses emitted at the horn mouths. In this checkout, `runs/play/sound-gallery/` contains the recorded excerpts, screenshots, logs and measurement script. The temporary tour scripts are outside the game.

## Windows and positional capture checks

Measured on 21 December 2026 on the Play PC through Play Specter.bat in singleplayer. The launcher passed its gm_construct check and ran specter_showcase. GMod opened a four-channel stream and a stereo stream, both at 48 kHz float. Test tones were emitted from the client and the local server. We recorded the spatial output and the first two channels of both Windows streams separately. Each tagged attack appeared on one route. The recordings include reflections and their decay.

| Input | Observation |
|---|---|
| World, client and local server events | The client tone 2.54 m away had a computed 7.405 ms direct path. The local server tone at 3.072 m had 8.956 ms. A server entity at the listener had zero direct delay. Both server tones went through the spatial mixer. |
| Ordinary game and channel sounds | A footstep, pistol shot and sound on the voice channel reached the spatial mixer. The voice-channel test used a clip, without a network voice call. |
| Pitch and stereo | A 960 Hz tone at 125% played at 1,200 Hz. The separate 1,110 Hz left and 1,290 Hz right tones stayed strongest on their respective sides. |
| Formats | 32-bit integer, float and extensible WAV and both plays of a short MP3 reached the spatial mixer. MP3, Vorbis and FLAC played as streams reached the second Windows stream. |
| UI and loop transport | A UI tone and a looping sound were on the first Windows stream. The loop went from 1,760 to 2,112 Hz, then decayed after stop. |
| Continuous playback | Both pilot tones in a 35-second stereo file over 4 MiB were present across the recording. Neither had any interior 50 ms window below 15% of its median level. |

Local evidence is under `runs/play/audio-routing/checked/`, including `hall.png`, `routing.txt`, `game.log` and the timestamped audio captures. These tests did not check speaker output, live multiplayer or a different game. A software recording can miss faults downstream of the mixer.

### Frame time and audio cost

The recording run and both performance runs loaded the same DLL (SHA-256 prefix `8bf37c8d2aa8`). The timing pair used the same view at 1366 x 768 with frame generation off and no audio recording. Each run streamed a stereo file while requesting local server sounds and batches of pitched positional effects every 2.5 seconds. The client measured PostRender intervals after five seconds of warmup. The 1% low is the reciprocal of the mean of the slowest 1% of intervals, rounding the frame count up.

| Workload | Native FPS, mean / 1% low | Traced FPS, mean / 1% low |
|---|---:|---:|
| 12 sources per batch, 15 s | 31.465 / 29.430 | 31.511 / 28.911 |
| 128 sources per batch, 12.2 s | 31.409 / 25.509 | 31.447 / 24.935 |
| Combined, 27.2 s | 31.440 / 27.530 | 31.482 / 26.997 |

The mean changed by +0.13% and the 1% low by -1.94%. This is one matched pair on one machine. In the traced run, 729 of 735 callbacks were admitted as individual plays. At the 128-voice limit, unclaimed sounds remained with the game and its Windows render stream. The game's own voice limit can still discard a request.

| Audio work in the traced run | Average | Highest observed |
|---|---:|---:|
| Listener, hulls, source updates and sound callbacks per game update | 0.0778 ms | 0.140 ms for the busiest two-second reporting interval, averaged across its updates |
| Spatial mix, 5,974 active blocks | 0.114 ms | 0.910 ms |
| Windows processing, 14,626 blocks | 0.013 ms | 0.147 ms |

The 0.1 ms game-thread target held on average. Individual updates can cost more. The largest single emission callback took 0.148 ms in the stress run and 0.642 ms in the format check. Sending a full batch of 128 sounds took 0.416 to 1.423 ms including game code, compared with 5.759 to 7.859 ms with tracing off. During reporting intervals that reached 128 voices, the main thread averaged 0.084 ms and spatial mixing averaged 0.201 ms per active block. Neither the routing nor the stress run logged an empty active output queue, lost recording block or a block taking 1 ms or longer. These counters time blocks of up to 256 frames, separately for each path.

See `runs/play/audio-routing/measurements.txt`, with per-frame logs in `comparison/` (native) and `stress/` (traced) under the same directory.

## Earlier positional-only measurements on the Play PC

Measured on 21 December 2026 in singleplayer, through Play Specter.bat, on the Core Ultra 5 225 and RTX 5060 Ti. The release passed the launcher's scene check in gm_construct before loading specter_showcase. Both performance runs used the same build and camera, native 1366 x 768 with Ray Reconstruction and both neural passes. Frame generation was disabled for timing. The listener faced along the concrete hall. An in-game PostRender hook recorded real frame intervals after a five-second warmup. The 1% low is the reciprocal of the mean of the slowest 1% of frame intervals, rounded up to whole frames.

| Workload | Game audio, average / 1% low | Specter, average / 1% low |
|---|---:|---:|
| Bursts of 12 sources over 15 s | 37.45 / 29.35 FPS | 37.42 / 28.94 FPS |
| Bursts of 128 sources over 12.2 s | 37.46 / 34.91 FPS | 37.44 / 30.26 FPS |

The test requests 128 simultaneous sources at varied positions and pitches every 2.5 seconds. Specter confirmed 128 concurrent voices. The native run received the same requests. The number the game's own mixer kept is unknown. The comparison measures this workload only, with one timed run per configuration. The 128-source average fell by 0.05%. The 1% low fell by 13.3%. The slowest five intervals include one 51.85 ms frame with tracing on. The 99th-percentile frame times were 27.91 ms off and 28.09 ms on. An earlier build also recorded a 52.12 ms frame with tracing off. The cause of the outliers is unresolved.

The audio worker checked paths at about 58 Hz. Across 5,426 logged active mixer blocks, none took over 1 ms. The longest took 0.370 ms. The weighted average during two-second reporting windows that reached 128 voices was approximately 0.202 ms over 2,142 blocks. Blocks contain up to 256 frames, including a shorter last block per WASAPI packet. No empty WASAPI queue was detected during active playback. This counter measures software starvation, not hardware output at the speakers.

Listener and nearby hull collection averaged about 0.067 ms per game update in the timed run, estimated from two-second means. This is separate from event dispatch. Starting 128 cached sounds in one frame took 0.35 to 0.61 ms for the whole batch. The first uncached sound call took 5.53 ms including game and file access. The native first call took 6.45 ms. The listener average met the 0.1 ms goal, while asset loading and bursts of sound events can take longer.

## Propagation checks

The test used 48 kHz stereo captures of the actual mix, generated test pulses and a moving tone. To measure direct arrivals separately, reflection, diffraction and binaural processing were disabled for one pass. All effects were enabled for the second pass. Windows queued 1,440 frames (30 ms) on this PC. Mixer times exclude the hardware and operating system latency.

| In-game check | Result |
|---|---|
| Air, 1 m and 20 m | Pulse onset at 2.917 ms and 58.313 ms |
| Moving 1 kHz source at 20 m/s with a small lateral offset | 1,061 Hz approaching and 945 Hz receding in two 180 ms windows on each side |
| Center of the 192-unit-wide concrete hall | Four reflected routes at 14.218 ms. The recorded return peaked at about 14.27 ms |
| Same 3.5-unit panel with different physical material | Metal transmitted 22.17 dB less than wood at 1 kHz with the direct route isolated |
| Sliding door model | Moving the door 67 units cleared the direct route. In the full mix the closed door also had a 19.68 ms edge path and 20.29 ms low-frequency path |
| Water | 3.048 m underwater took 2.063 ms. A mixed air/water path arrived at 7.833 ms |
| Source on the right | Right channel peaked 34 samples (0.708 ms) before the left. Stereo panning without the head model removed that delay |
| Game assets | A locally emitted pistol shot and footstep both produced samples in Specter's mixer |

These are game and mixer checks. They do not establish that an estimated material matches a real construction of unknown thickness, or that headphone localization suits a particular listener.
