# Alder Vale

Open [project.cairn](project.cairn) from the Hub, or load
[valley.cairn](valley.cairn) as a scene. The starting camera is on a clearing
at the origin. Under **Lighting → Forest**, choose **Ridge**, **Grove**,
**River**, **Woodland**, **Valley**, **Shallows** or **Golden bend** to move just the editor camera.
**Shallows** places the camera 1.3 m above the higher of the bank and the
water at the reed bed. The three river views require the river toggle.
**Golden bend** shares its framing with `golden.png` in the `--air-only`
capture. For the matching weather, choose **Apply sun shower**. This
changes the sun, ambient light, sky, rain and cloud cover together. Undo restores them. Turn off the
editor grid when inspecting areas below the origin.

In another editable scene, use **GameObject → Forest landscape...** or
**Lighting → Create forest landscape**. The Lighting panel has controls for
seed, tree density, undergrowth, relief, river, wind, rain, canopy mist,
cloud cover and tree distance. With distant hills enabled, the distance
slider controls tree detail. The first four controls and the river toggle rebuild the
field. Weather and distance changes reuse the existing instance buffers.
Removing the forest restores the ordinary scene. Existing meshes and colliders remain
in place, so remove any overlapping floor from a starter scene if needed.

The playable forest occupies a fixed 768 m square. The shader uses the included
[woodland materials](../../crates/cairn-render/src/forest/materials/README.md).
An explicit Water marker takes priority over the automatic river surface.
For the automatic river, the renderer bounds each two-metre tile from
all its terrain vertices, including the finer shoreline. When every
potentially wet tile is outside the view or screened by terrain it skips
the water pass and planar capture. This keeps 576 KiB of height bounds
plus the wet tile positions per river field. Rain still uses the moving
wave surface. Authored mirrors keep their own capture.
The generated river shares sun, cloud shadows and canopy mist with the
forest. Direct glints disappear below blocking branches. The water still
reflects the sky and trees there. The closest solar highlights use
the engine's blocker search and finite sun disk to soften leaf shadows.
The renderer filters shallow refraction
over up to four pixels and checks each tap against opaque depth. The
filter fades out between 2.5 and 4 m along the view ray. Hidden geometry
and objects beyond the screen remain unavailable for refraction.

The automatic river derives a current map from the actual bed at
half-metre intervals. Two scales of ripples follow bends and change
speed with depth and nearby obstructions. Wind and rain modify the
surface, while water level and estimated discharge stay fixed. The
[current model](../../crates/cairn-render/src/experimental_water/README.md#generated-river-current)
uses 601,428 bytes of texture data before driver padding.

Near stones, the current splits around the exposed waterline. The
generator intersects each rock with the mean water plane and checks
whether the ground actually leaves room for water there. Small breaking
crests and patches of bubbles drift downstream. In sunlight the ripples
also focus light onto the bed, fading with depth, cloud cover and rain.
This models the appearance of shallow water. Rocks do not displace
the water mesh or apply forces to other objects. Wakes follow generated
stones only. Their contact radii use the mean water level, so the exact
intersection can move slightly as the larger waves pass.

The walking controller follows the terrain mesh and resolves trunk contacts.
It can walk along the river bed. This sample has no swimming or buoyancy.
The terrain uses 2 m squares inland, 1 m squares along the channel
and 25 cm squares in a narrow strip at the wet edge. The finest grid
keeps all metre anchors. Coarse triangles split along shared edges to
match the finer grid, also where the boundary crosses a render cell.
The inner banks favour shallow shingle bars. A seeded field also
controls the shape of the turf lip, the mix of sediment and grass,
rush height, sedge density and the distribution of stones. Walking and
the current map sample the resulting ground. The added profile varies
the bed by up to 24 cm before triangulation in the 2.1 to 7 m bank band.
Recheck hand-placed props near the river after changing the seed or
updating an older scene, even with the same seed. No scene field is
required for the new profile. Disabling the river skips both refinement
steps and the stone generator.

## Distant hills

The **Valley** camera looks across the entire clearing from 52 m above
the origin. Use **Hide distant hills** and **Show distant hills** to
compare the horizon. Alder Vale and new forests created in the editor
enable this setting. Older scene files that omit `forest.horizon`
keep their existing sky. The Rust default is also off.

With hills enabled, trees on the playable ground can stay visible up to
the camera's far plane. Lower **Detail distance** to simplify them earlier
in both the main view and river reflections. Each distant tree gradually
loses its depth and wind deformation. Once the whole 32 m cell is flat,
the renderer uses the same four outer corners for a two-triangle cutout.
Narrow fields of view below 30 degrees preserve the relief farther away.
The setting does not extend the camera clipping range. Without hills,
**Distance** retains the original tree cutoff.

The background extends from the edge of the square to a radius of 2.58 km.
It uses 64 unevenly spaced contours. Each gap can hold one, two, four or
eight overlapping rows of crowns. The height difference between contours
and the viewing angle from above the valley determine how many are needed.
Sparse areas can skip them entirely. Every distant tree now has a
single anchor on a terrain triangle. Its crown turns around the vertical
axis independently, keeping the trunk upright on steep slopes and at
the edges of clearings. Density controls whether a tree is planted.
Away from a crest the spacing increases with distance outside the
playable square. Each contour compares the slope into and out of a
ridge against sight lines from two valley elevations. On exposed crests
the renderer keeps a closer spacing and staggers another row just
in front. The test only runs when building the hills. Panning or
changing lenses cannot change which trees are planted. Aspen crowns
stay narrow and individual trees vary in age and branch spread.

Open slopes use two rotated scales of the overhead meadow capture.
The estimated pixel footprint controls filtering and attenuates
small clumps in distant views. This adds no new atlas layers.
The distant terrain and trees share a depth value. The renderer clips
the buried part of each captured trunk at its anchor on the supporting
triangle. A 1280 × 1280 RGBA8 lookup records the nearest tree within
12 m of each texel centre. The map costs 6.25 MiB per forest, including
when the hills are disabled. Building the hills fills it once. Two bytes
store the tree coordinates modulo 32 m with 12.5 cm steps. The other
two store the height and half width in six bits each and the captured
view in four bits. The shader unwraps against the texel centre, so a
change in camera angle cannot move the stored root.

The terrain shader looks up the tree overhead and two candidates along
the sun ray. At each position it blends the lighting from three nearby
texels while keeping their trunk coordinates separate. It projects
trunks and rounded crowns onto the local slope.
Under oblique sunlight the crown shadow includes the captured foliage
opacity. At noon and for coarse footprints it uses the projected volume.
The contact shade stays at the base when the sun moves. This is an
approximation. Roots can share a texel in dense stands, the slope can
change across a shadow and grazing projections are limited in length.
A canopy surface between the rows
stores the highest neighbour in eight directions. Changing the sun angle
updates shading on the surface and on the nine tree silhouettes used
along the ridges. The positions depend on the scene seed, terrain relief
and tree density. Moving sideways changes the alignment of the ridges.
Perspective views inside the square and the planar water reflection
each cull 16 angular sectors against their own view frustum. Separate
bounds for successive batches of 192 quads trim the invisible ends
of each sector. Partly visible batches keep every quad, including
the margin for camera-facing crowns. The renderer visits the nearer
sectors first and reverses the order of whole quads within each sector.
This keeps the same layer order across sector boundaries and puts
each crown in front of its supporting terrain. The first opaque sample
writes the shared depth just ahead of sky. A strict depth test rejects
subsequent layers there. Transparent holes in a crown leave the sample
available to the next tree or the ground. The foreground scene still
uses its original depth test. This applies to the main image, surface
outputs for screen reflections and planar mirrors.
Each visible sector costs a single draw. The renderer uses local 16-bit
indices when all sectors fit. Denser settings can use global 32-bit
indices. Each vertex occupies 12 bytes, with X and Z rounded to 1/12 m,
elevation to 1/56 m and crown half-width to 1/2048 m.
The seam at the playable boundary retains its exact coordinates.
Orthographic cameras and cameras whose
XZ position leaves the square skip the background. Enabling the hills
allocates vertex and index buffers that are reused across toggles until
the forest is rebuilt.

The renderer projects the ridges at their world positions and places
their depth just in front of the sky. The foreground camera retains
its normal clipping range. Depth-based effects see the hills near the
far plane. The distant crowns have no collision, local lights or individual
shadow casters. Their mutual shade approximates the surrounding stand.
The walking area and the reported number of planted trees stay the same.
At high magnification or from far above the valley, repeated shapes and
rows can still be visible on steep slopes.

## Clouds and lighting

Alder Vale uses the visible **CloudLayer** marker. Its sky follows the rain
setting. **Set cloud cover** switches to a value stored in the forest.
New forests created in the editor start with this control enabled.
**Cloud cover** ranges from 0 to 1 and controls the density threshold.
Zero clears both the clouds and their shadows. **Follow CloudLayer marker**
removes the override, so hiding or removing the marker clears the sky.
A forest loaded without either setting retains its previous clear sky.

The lower cloud layer starts at 1,250 m. Its bases vary in height and
its tops lean with the wind. Sunlit edges respond to local density.
A thin sheet of high streaks at 7,900 m moves twice as fast and is
visible through the gaps. It is an approximation for views from below
and has no separate shadows. Both layers share the wind setting and
turn off when cover reaches zero.

A 192 × 192 map projects direct sunlight through the cloud layer onto the
woodland. It follows the wind, sun and height of each surface. The same
transmission is applied to canopy mist and automatic river glints. This
map uses 144 KiB. Authored objects and explicitly placed water still
use their own lighting. Planar water reflects the cloud shapes and
the shaded trees through a separate depth-tested view. The reflected sky
uses fewer steps than the main sky, so some finer detail can differ.

The generated river only draws reflection rows that can intersect a
one-metre band around the mean surface height. Its dedicated camera
reserves five percent on each edge at the same resolution so displaced
rays near the screen border can still see trees. The shader estimates
how far each reflection travels beyond the water using the depth in this
view. Reflections pinned to rocks move less than the distant treeline.
Five colour taps follow the projected distribution of wave slopes. A
near-horizontal ray also checks for sky leaking through a thin clipped
bank. These [reflection estimates](../../crates/cairn-render/src/experimental_water/README.md#depth-dependent-river-reflections)
use the existing mirror textures. All samples stay inside the rendered
strip, including its three extra filtering rows on each side. The forest culling frustum, reflected sky,
meshes and clouds use the same bounds. An authored water marker or
mirror keeps the entire target.

With Low or Medium cloud quality and a perspective camera, the renderer
checks that the entire view frustum lies below the cloud layer. When it
does, each 2 × 2 footprint needs at most one cloud ray. A full-resolution
depth test preserves the edges of branches and leaves. This costs about
3.96 MiB of temporary GPU memory at 1080p. High and Ultra quality always
integrate per pixel. The same applies when the view can enter the layer.

### Light under the canopy

The forest gathers diffuse light from nine locations around each
one-metre column. It estimates the colour reflected by grass and litter
from their filtered textures, slope, shore height and overhead cover.
The sun shadow atlas and projected clouds modulate the incident light
on the ground and at the top of each crown. A leaf layer scatters warm
light downwards and screens some of the blue skylight. The submerged
riverbed contributes very little.

The 80 × 80 × 16 grid follows the main camera in whole steps of 1 m
horizontally and 1.5 m vertically. It spans 80 × 80 m and 24 m of height.
The field fades with the continuous eye position before the last probe.
Nearby vertices in the main and mirrored views sample the same field.
Use **Diffuse GI** to inspect indirect light on generated geometry.
The field updates with the sun, crowns, clouds and shadows even if
canopy mist is zero. `SceneRenderer::set_forest_bounce(false)` disables
the gather and contribution without rebuilding the forest.

This approximation uses the topmost crown layer and the 2 m terrain
lattice. It misses small occluders, precise shoreline triangles and
multiple reflections. Local lights and authored objects do not emit
into the grid. Authored geometry can still cast directional shadows
on the sampled points. The field and height map occupy 819,200 and
592,900 bytes before driver padding. These allocations remain resident
while the forest is present, including when the pass is disabled.

## Reproduce the renders

Run from the repository root with a working wgpu adapter.

For the 30-second tour, choose a fresh output directory with room for
900 PNGs (about 4 GiB). The example creates the `frames` directory and
stops if it already exists.

```sh
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/tour --1080p --showreel
ffmpeg -framerate 30 -i target/alder-vale/tour/frames/frame-%04d.png -frames:v 900 -vf scale=out_color_matrix=bt709 -colorspace bt709 -color_primaries bt709 -color_trc bt709 -c:v libx264 -crf 16 -pix_fmt yuv420p -movflags +faststart -n target/alder-vale/tour/valley.mp4
```

The camera cuts from the hills to grass at 5 s, the woodland floor at
9 s, a shrub at 13 s, the bank at 17 s and the sun shower at 20 s.
The final four seconds show 2,049 dusk lights. The first four are fixed
and 2,045 move. Simulation advances by 1/30 s per image regardless of
GPU or encoding speed. Use the separate timed paths for performance data.

For stills and timed runs, use any of the following commands.

```sh
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/fast --no-planar
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/hd --1080p --flight --walk --lod-check --floor-check --crown-check --hills-check
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/grove --1080p --understory-check --understory-walk
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/light --1080p --bounce-only --profile
cargo run --release --locked -p cairn-render --example forest_valley -- target/alder-vale/compare --1080p --range-only --crest-check --stills-only
```

For the fixed camera list, `--stills-only` renders just the saved pose
of each view and logs geometry counts. It skips timed repetitions,
variant probes and subsequent motion paths. Use it for comparing PNGs
on a busy GPU. Omit it for performance and lighting checks.

The seven PNGs show a ridge, the river, the grove, a sun shower, the meadow,
the bank and a view uphill from under the canopy. The sun shower lights the river from upstream and the left, overriding
the lighting and weather for that view only. It uses the same preset as
the editor and the optional 240-frame sequence. The driver
also verifies a separate point-light scene where
the 129th light illuminates the center pixel and removal restores its color.
The optional flight traverses the river over 150 frames and saves three
checkpoints while timing the moving view separately. The optional walk
traverses the clearing toward the tree line at a height of 1.58 m over
the actual terrain. It times 120 frames after eight warm-up frames and
saves three checkpoints. Use `--understory-walk` to time a second 120-frame
path through the grove that turns uphill near the Woodland camera. All
paths use scripted camera positions.
The timing report includes the five slowest frame indices and the
number of frames above the 16.67 ms budget for 60 Hz.
Use `--bend-check` to repeat frames 0, 6, 9, 15 and 74 of the rainy flight
at a fixed camera, pose and weather time. Each gets 20 warm-up frames and
32 measured frames so the GPU timing averages settle on a single view.
Use `--1080p --bend-only --profile` for just these five captures, then add
`--no-planar` to measure the same bend without the mirror.
Use `--1080p --hotspots-only --profile` to repeat those five frames
alongside mirror flight frames 0, 37, 70, 111 and 149, birch arc frames
0, 44, 54, 60 and 111 and woodland walk frames 36 and 116. The cameras
use the exact positions, orientations
and animation clocks from the moving paths. The per-pass GPU averages
exclude the uninstrumented parts of the frame.
Use `--water-check` for five extra views of the glint under a tree,
the upstream channel, reeds, shallows and outflow. The glint view reproduces frame
120 of `--sequence` at 4 s. It temporarily adds a Water marker with the
same extent, checks that the image changes and then compares the restored
river with the original at a fixed clock. Add `--no-planar --no-mist`
to exercise the sky reflection and analytical haze paths.
Use `--wake-check` for three more views near exposed rocks, or
`--wake-only` to skip all other views. Each comparison toggles only the
rock ripples and foam. It subtracts the matching water image without
wakes at two clock times and checks that the difference changes, then
restores the original time. The PNGs with the suffix `-without` use the
same light, refraction and bottom focusing as the original. For timings
with wakes disabled from startup, add `--no-wakes`.

Use `--mirror-only` for eight fixed views of the river from the surface
to the valley. The comparison images ending in `-without-parallax`
keep the old horizontal offset lookup. The check restores the new
reflection, compares the full image and measures small and large
time steps in three views. Waterline also tests for a horizontal sky
leak just below a shaded bank. Use `--no-planar` to verify that switching
the lookup has no effect with the mirror off. Use `--mirror-check` to
include the tests in a longer run. `--mirror-flight` times 150 frames
rising from 52 cm to 6.17 m above the mean level in a sun shower.
Add `--no-parallax` to time the original lookup or use
`--mirror-sequence` to save a separate 240-frame clip at 30 Hz.

Use `--current-only` for a low pass over the channel in Surface, Sweep
and Runout plus the standard river views. Add `--growth-check`,
`--wake-check` and `--water-check` for 12 paired views including a sun
shower and the shallows. The files ending in `-without-current` use the
analytical ripples at the same instant and camera. The check restores
each view and compares 20 µs across each advection reset with 35 ms of
ordinary movement. `--current-check` adds these checks to the main suite.
Use `--no-current` for separate baseline timings or `--current-sequence`
for a 240-frame flight just above the surface at 30 Hz.

Use `--hills-check` to capture four extra panoramas, including a sun
shower, and compare the Valley view with and without the ridges. The
test checks the foreground, the planted tree counts and restoration at
a fixed time. Add `--no-hills` for separate timings with the background
disabled from startup.
Use `--lod-check` to aim at a tall crown north of the clearing. The
driver captures one frame on each side of 8, 9.5, 11, 12.5, 14, 36, 42, 94 and 106 m. It freezes
the clock, moves the camera 2 mm and checks the mean absolute RGB change
in the central third of the width and half of the height. This checks
the edges and three interior points of the closest transition on one tree. Check the full path in motion
for grain and silhouette changes.
Use `--crown-check` for three timed close-ups on the western, northern
and eastern edges of the clearing. Each compares the central quarter
of the image with wind on and off at a fixed time, then verifies that
restoring the wind restores the image to within four levels per channel.
Use `--leaves-check` for Poplar, Canopy and Fringe, looking up into
the crowns at horizontal distances of 17, 24 and 35 m. They repeat
the wind test. `--leaves-only` includes the same three shots and
the River, Grove and Sunshower views. The 2 mm motion test in
`--lod-check` also samples the middle of both tree fades (39 and 100 m).

Use `--twigs-check` to look through the lower birch crown from three
angles. Underleaf, Twigs and Sideleaf capture the beginning, midpoint
and end of a 5.6 m lateral move. The wind test compares the centre of
each frame with still air and verifies restoration at fixed time.
A second check reverses the sun, saves each `-reverse.png`, and compares
shaded, unlit and normal output. The normal pass clears the sky to black,
so its coverage isolates geometry in the unlit view, which includes sky.
`--twigs-only` selects just these views. `--twigs-sequence` exports the
same path as 240 frames with a moving wind field.

Use `--growth-only` for Banks, Stand and Clearing in the sun shower.
The camera descends 13.4 m over 49 m of river. Stand also rebuilds
the scene with 35% of the original density parameter, writes
`stand-thinned.png` and verifies that the centre of the frame is
restored after the second rebuild. `--growth-check` retains the other
views. `--growth-sequence` exports the descent as 240 frames at 30 Hz.

Use `--transmission-only` for six comparisons of the current canopy
lighting with the original wrapped shading. River, Sunshower and
Woodland retain their usual lighting. Gold-leaf, Crownlight and Rim
follow the same silver birch with a low sun behind it. `--transmission-check`
keeps the other requested views. Add `--leaves-check --twigs-check`
for ten pairs in total. The `-without-transmission.png` frames use
the same time, coverage, exposure and wind as their counterparts.
The test toggles the feature back on, checks for drift and compares
the shadow diagnostic with both lighting models. With diffuse bounce
off it also checks sky lighting after turning the sun around the vertical
axis. `--transmission-sequence` exports the eight-second camera arc.

Use `--dapple-check` to compare Grove, Woodland, Dapple, Saplings and
Sunflecks at the same time with and without individual shoot shadows.
Each `-coarse.png` keeps the same light, wind and cascade blending.
The check verifies restoration after switching back and checks the
single-map fallback on Dapple. Saplings adds 4, 65 and 129 point lights
in place, drops back to four, then removes all of them. Only lamp 129
has nonzero colour. Its image is saved as `saplings-lamp.png`.
`--dapple-only` selects the five views. `--no-leaf-shadows` bypasses
the extra casters and paired comparisons for timing.

Use `--bark-check` to capture Bole, Fork, Birch, Poplar-bark and Roots.
Each gets a wet companion at the same clock and cloud cover with falling
rain disabled. The check compares the middle third in X and middle half
in Y, then restores the dry frame. This measures the response of the
whole crop, including other visible plants and haze. `--bark-only`
restricts the run to these views. `--bark-walk` times a 120-frame arc
from the base of the birch towards the canopy. `--bark-sequence` writes
the same camera path over 240 frames for playback at 30 Hz.
For the spreading tree, `--lod-check` compares the same central region
as the camera moves 2 mm across 5, 7, 8, 9, 11 and 14 m. These cover
both the shadow and visible stem transitions. Inspect `stem-5.png`
through `stem-14.png` for alignment and silhouette changes.

Use `--floor-check` for four additional timed views. The camera looks
across the grass, at one trunk in dry weather and rain, and uphill from
the forest floor. The paired views hold cloud cover and camera position
fixed. The driver also writes an untimed wet frame with screen-space
reflections enabled, then restores dry conditions and checks for RGB
drift above one level per channel.
Use `--rain-only` for the dry River control, Sunshower, Drops, Downpour,
Showers and Shelter. `--rain-check` adds these checks to the main run.
They isolate airborne rain and impact particles by disabling each draw
at a fixed camera, sky and clock. The drop close-up also changes just
the water time by 70 ms and checks the signed particle difference.
`--no-drops` skips the particle checks and both particle draws for
timings with the wet materials, mist, cloud shadows and ripples intact.
Use `--rain-sequence` to move from 59 cm above the impact sites to a
10.5 m panorama in eight seconds.

Use `--lamps-only --profile` to time three fixed dusk views with 4, 33,
129 and 257 live emitters. One in five is a spot light. Each viewpoint
has its own distribution of lights out to 57.5 m. The final step removes
all but the first four, then checks the image against its original state
and verifies that capacity is retained. Use `--lamps-check` to run this
before the other tests. This workload stresses local illumination and
does not represent the daytime traversal.

Add `--lamp-motion` to `--lamps-only` or `--lamps-check` for 90 frames
per camera with the 253 extra lights moving in three dimensions. The
first four remain fixed. The test samples three phases, sets the moving
lights back to their original positions, changes their colours to black
without changing their masks, and checks for residual illumination.
At Bend the test first overlaps 772 dark point lights at the camera
with a range of 120 m. The resulting dense grid must fall back to
direct mask traversal and reproduce the 257-lamp image. The test
then measures 1,029 distributed emitters and removes only lamp 1,029
to verify a contribution from page 33.

Use `--lamps-only --lamp-orbit --profile --1080p` to include a 90-frame
camera move over the bend with 2,049 scene lights. The first four stay
fixed. The other lights move and change range, and spots turn. Seven
samples replay the same camera, wind, water and lights with
`SceneRenderer::set_dynamic_light_lists(false)`. The control and readback
are outside the timer. The final frames return to 257 and four lights
and check for stale illumination.

Use `--leaf-lamps-only` for four frozen dusk close-ups or add
`--leaf-lamps-check` to the normal run. Fern and Twig use a point source.
Blade and Meadow use a spot aimed at the plant. Each view repeats with
the same emitter in slots 1, 5, 129, 1,029 and back in slot 1. Earlier
slots have black emitters. This isolates changes at the uniform, tiled
and direct page boundaries from the cost of many overlapping lights.
The paired `-opaque.png` images disable only the rear lobe via
`SceneRenderer::set_forest_lamp_transmission(false)`. Use
`--leaf-lamps-sequence` for an eight-second sweep of emitter 5
behind a fern as the camera moves.

Use `--sky-order-check` to compare the native sky with a project shader
emitting the same color at near clip depth. It checks ordinary HDR and
screen-space reflection targets, an invalid edit and restoration from
the shader cache. Add `--cloud-check` to include Fair Weather. In forest
views the renderer draws the built-in sky after opaque geometry and
cutouts, including the planar reflection. Covered pixels can skip the
atmospheric shader. Project overrides retain the original draw order.

Use `--cloud-only` for five views across the cloud deck with and without
rain. `--cloud-check` includes them in the standard run. Fair Weather
and Sunbreak isolate the upper third of the frame with foreground rain
disabled. The checks move the camera up by 10 cm with fixed weather,
advance wind by one frame and 18 seconds, cross the wind clock wrap,
compare Medium against Ultra and verify that switching clouds off and
back on restores the image. `--cloud-sequence` exports an eight-second
pan across the sky in the sun shower.

Use `--belt-only` for three close views of the summit during the rainy
ascent. `--belt-check` includes them in the standard run. Each compares
the same trees with detail distances of 500, 430 and 180 m. Summit also
finds a cell switching to two triangles per tree, measures the visual
change and checks the original distance limit with the hills hidden.
`--belt-sequence` exports the eight-second telephoto pass.

Use `--air-only` for the distant forest in rain and four views rising
from the meander to the hills. `--air-check` includes them in the standard
run. The telephoto check measures local contrast, doubles the mist,
switches off all illumination, crosses the zero setting and restores the
original frame. `--air-flight` times 150 positions on the ascent.
`--air-sequence` exports the eight-second camera move at 30 Hz.
To check the shared depth lookup on a GPU, run
`cargo test --release -p cairn-render --lib forest::mist::probes -- --ignored`.

Use `--range-only` for six views of the distant hills, including a
telephoto flight and two views across the edge of the playable forest.
Three of them isolate the hills by toggling the backdrop in normal view.
The checks reverse the sun, restore the original lighting and compare
normal changes after lateral camera movements of 2 mm and 25 cm.
`--range-check` includes them in a regular run. `--range-sequence`
exports an eight-second descent from 101 to 46 m at 30 Hz.

Use `--crest-only` for four views across the northern ridge. Treetops
starts with a 7° vertical field of view, Overlook includes the nearer
crowns and Glade widens to 18°. Hillside uses a 5.7° lens and saves
`hillside-west.png` and `hillside-east.png` in sun visibility mode.
The same sun and camera movement checks apply to all four.
`--crest-check` includes them in a regular run.
`--crest-sequence` exports the eight-second tracking shot at 30 Hz.

Use `--skyline-only` for three positions on the flight down to the
opposite tree line. Each reverses the horizontal sun direction, checks
for a lighting response, verifies stable unlit colour and normals, then
restores the original frame. `--skyline-check` includes the checks in a
normal run. `--skyline-sequence` exports the flight at 30 Hz for eight
seconds. Combine `--skyline-check` with `--lod-check` to check the
94–106 m transition on a single crown.

Use `--shingle-only` for Turf, Lip, Spit and Shingle in a sun shower.
The close view switches to a second seed and back at a fixed clock,
checking the waterline contact count, triangle count and pixel recovery.
Use `--shingle-check` to include these in a normal run or
`--shingle-sequence` to export the 25 m descent in 240 frames at 30 Hz.
Run `--wake-check` as well to isolate moving foam around rock contacts.

Use `--bramble-only` for Bramble, Shoot, Brake and Blossom under the
trees. The example compares still air and wind, saves wet captures
with the rain particles disabled and checks for exact restoration
within tolerance. Blossom also compares dry and wet surface normals.
The camera crosses 4.5, 7.96, 8 and 44 m with a 2 mm step.
`--bramble-check` includes the checks in a normal run.
`--bramble-sequence` exports the dry arc at 30 Hz for 240 frames.
`--blossom-sequence` opens at a 16° field of view on a flowering cane
in the rain, then widens to 42° before joining the same arc.

Use `--fern-only` for Frond, Fern, Colony, Shade and Hollow. The first
three follow the same plant. All five check the wind response of the
centre of the image and restoration. The camera steps 2 mm across 4.5,
7.96 and 8 m from the root and across 44 m of horizontal distance.
The 8 m step must also reduce the number of detailed plants. Add these
checks to a normal run with `--fern-check`. Use `--fern-sequence` to
export 240 frames around the colony for playback at 30 Hz.

Use `--rush-only` for four views along the waterline from inside the
sedges to above the channel. The check changes wind at a fixed clock,
restores each image and moves the camera 2 mm across all five detail
boundaries with a patch of exposed bank at the centre. `--rush-check`
adds those views to the main suite. `--rush-sequence` exports the
15 m flight along the bank as 240 frames at 30 Hz.

Use `--tree-only --1080p --profile` for a wide and a closer shot of each
tree family. The six cameras test still air and restoration under wind.
Use `--tree-check` to include them in the longer suite. `--tree-sequence`
orbits the same trees for 80 frames each at 30 Hz. Under `--rush-check`,
Sedge-bed, Reed-feet and Rush-line match the bank cameras and simulation
times at 17, 18 and 19 seconds of the tour.

Use `--shrub-check` for three views of the shrub on the east bank.
`--shrub-only` isolates them. The cameras approach from 15 m to 2.65 m
and orbit about 87 degrees. Each view checks the submitted shrub count
and compares frozen images with and without wind. The test also steps
the camera 2 mm across 5, 6, 7, 8 and 9 m along the Z axis. Use
`--shrub-sequence` to export the continuous orbit in 240 frames.

Use `--grass-check` to capture a view from 79 cm, a standing view and
the clearing from above. The first two compare wind on and off at a fixed
time and check restoration. Stems and Terrace repeat that test on the
right bank with the distant strip tier present. High-grass looks down
from 64 m and verifies that the view submits no grass geometry while
still responding to wind. The camera also crosses the 8, 10.5, 14.5,
31 and 56 m distance thresholds in 2 mm steps above the same 2 m patch.
The mean absolute RGB change in the centre must stay below 2.5/255.
Crosslight and Far-slope use narrow fields of view to inspect a grazing
angle and the opposite hillside. Panicles, Haying and Rise sample the
start, midpoint and end of `--panicle-sequence`, an eight-second camera
move from 46 cm above the roots to 4.16 m. Those three views and
Crosslight also check wind and restoration. Far-slope checks that both
outer tiers are visible, stops and restores the wind and checks the
same pixel threshold. A second ray across the hillside checks 56 and
114 m in 2 mm steps with a narrow lens. Use `--swath-sequence` to
export 240 frames pulling back from Crosslight to Far-slope.
Use `--grass-only` for these checks and the meadow and bank views alone.
Use `--sky-check` to capture a wide sky view and check cloud shadows
from above. It compares the top third of that sky with full-resolution
integration. The test runs after timings because it removes the river
and rebuilds the terrain. It disables mist and freezes the vegetation. It moves only the cloud clock, checks the ground with
clouds disabled, then restores the original time and quality setting.
Use `--no-mist` to skip canopy light scattering. Use `--mist-check` with mist
enabled to capture a comparison image, then check that restoring the
setting restores the original colors at the same camera and clock time.
Use `--profile` to print moving averages for sun shadows, cloud shadows,
scattering, diffuse bounce, planar geometry and the main scene for each
view and every fifteenth flight frame. The label reports
GPU timestamps when supported or CPU encoding time otherwise. Other passes
and submission overhead are included only in the synchronized frame time.
`Cairn reflected geometry` covers the planar render pass including the sky
and excludes the later cloud and water passes. Cubemap capture faces skip
these timestamps so a probe bake cannot exhaust the frame's query pool.
The render debugger lists only the latest resolved frame's active passes.
`--mirror-check` also switches planar reflection off and on at Waterline,
checks its timing disappears and returns, and verifies the restored image.
Pass `--sequence` for a slower 8-second sun shower camera move. It saves
240 numbered PNGs to the `frames` subdirectory for playback at 30 fps.
Use `--walk-sequence` instead to follow the walking path at half speed,
rising from 0.79 m above the grass to the walking height of 1.58 m.
Use `--understory-sequence` to follow the uphill path at 1.58 m.
Use `--crown-sequence` to approach the aspen from 15.5 m, through the
transition to individual shoots and into the lower canopy.
Use `--hills-sequence` for a lateral glide from the Valley camera.
Use `--bank-sequence` to move from the reeds past the Shallows view
and rise over the river. Each sequence runs for eight seconds at 30 fps.
Use `--wake-sequence` to track the boulder in the Eddy view before
lifting the camera above the bank in dry weather.
This optional export takes several hundred MB and is excluded from timings.

Except for the bend test, each timed fixed view uses 32 synchronized offscreen frames after eight warm-up frames.
It includes submission and waiting on the GPU. It excludes initial scene
generation, readback, PNG encoding, editor UI, simulation and presentation.
SSR and contact occlusion are off. Planar water reflections are on unless
disabled by the command line.

The visible tree counter counts submitted roots once, including occluded
trees and distant trees outside the image in partially visible cells. Draw
counts and triangle counts refer to the main woodland pass.
The full-detail estimate substitutes the nearest tree mesh once per root.
The actual triangle count includes both meshes during detail transitions.
Resident bytes count vertex, index and instance buffers only. Atlas textures,
shadow maps and frame targets consume additional memory.

Use `--bounce-check` for frozen lighting comparisons on River, Grove,
Sunshower and Woodland. `--bounce-only` restricts the run to those views.
Each saves a second image with the field disabled, checks for a difference
and verifies restoration. Woodland also saves the diffuse diagnostic,
checks its response to cloud cover and isolates the sun contribution
with the field enabled and disabled. Use `--no-bounce` for baseline
timings without these comparisons.

### Continuous forest playback

Run from the repository root with a timestamp-capable GPU.

```sh
cargo run --release -p cairn-render --example forest_valley -- target/vale-fast --1080p --playback
cargo run --release -p cairn-render --example forest_valley -- target/vale-full --1080p --playback --forest-quality
```

The two runs follow the same six paths and animation clocks as
`--flight --air-flight --mirror-flight --walk --understory-walk --bark-walk`.
Each route starts after eight warm-up frames. Playback allows up to two
submitted frames at once. FPS includes CPU frame production and waiting
for the final GPU submission. The separate `playback.csv` records GPU time
between command encoder markers, in milliseconds per frame. Results
exclude editor UI, presentation, image export and startup. The ordinary
motion checks still wait for each frame and measure single-frame latency.

The default mode reduces geometry for reflections and shadow cascades.
Trees switch to silhouettes sooner in those passes. Small plants fade out
sooner there, so reflected vegetation and shadows can differ visibly.
The main view keeps the same tree distances and grass roots. Regular
two-metre patches at 8–14.5 m reuse fewer cross sections per blade
(19 triangles per group of five blades instead of 39). Telephoto views
keep their original bends. Use `SceneRenderer::set_forest_performance(false)`
or the example's `--forest-quality` to restore the previous levels.

On the GTX 1650 at native 1920 × 1080 with planar water and forest bounce
enabled, SSR and contact shadows disabled, three performance
measurements (810 frames each, a quality run between the second and third)
gave 75.79, 72.73 and 73.58 FPS. The slowest route average was 63.44 FPS
on the woodland walk. GPU p95 across 2,430 frames was 15.82 ms and 41
frames exceeded 16.67 ms, with a peak of 27.82 ms. The quality run gave
68.41 FPS and 72 GPU frames above budget out of 810. The separate
synchronized run averaged 15.76 ms with 278 of 810 frames above budget.
Background load varied during these runs. Use the same mode for comparisons.

### Projected shadows on the distant slopes

The offscreen GTX 1650 checks at 1920 × 1080 used
`--range-only --crest-check --profile` with the same settings as playback.
All seven direction checks restored the original visibility and normals
within one channel level. The camera step of 2 mm changed mean normals
by 0.110–0.509 levels out of 255. The isolated tree on Hillside darkened
3,079 and 3,983 pixels on the expected sides in the two low sun tests,
with zero opposite changes above the threshold in either region. At
1280 × 720 those counts were 1,370 and 1,755. This checks a specific
clearing in the example, separately from the terrain alignment tests.

The map adds 4 MiB compared to the old scalar footprint. Projected
shadows cost most when distant ground fills the screen. North Rim went
from 10.13 ms to 14.75 ms and East Rim from 8.46 ms to 13.33 ms per
synchronized frame. The final Glade measurement was 15.58 ms on average,
16.09 ms at p95. These runs included background compiler activity.

The six-route 1080p playback measured 74.72, 70.26 and 70.67 FPS
(71.83 FPS combined). GPU p95 was 16.57 ms. Of 2,430 frames, 114
exceeded 16.67 ms, including 87 on the rainy ascent. The earlier
footprint map had 41 late frames under the same playback protocol.
The continuous test excludes presentation. The separately recorded
240-frame crest flight is a 30 Hz export.

### Northern crest and clearing checks before projected shadows

The 1080p offscreen GTX 1650 run used planar reflections and forest
bounce, with SSR and contact shadows disabled. In the six lighting
checks the original sun restored the horizon mask without a single
unstable sample. A lateral 2 mm step changed the mean normal channel
by 0.108–0.499 levels out of 255, compared with 8.203–16.112 at 25 cm.

The table compares the same new geometry before and after trimming
the ends of the sector draws. Counts include the foreground forest.

| View | Triangles before | Triangles after | Hill draws before | Hill draws after |
|---|---:|---:|---:|---:|
| Treetops | 49,900 | 16,128 | 3 | 1 |
| North Rim | 73,378 | 41,180 | 4 | 2 |
| East Rim | 112,736 | 45,604 | 6 | 2 |
| Ridge | 424,181 | 372,101 | 7 | 4 |

Of 65 captures, 54 files matched byte for byte. The other 11 differed
by at most one level per RGB channel, on at most 49 pixels per image.
The six moving routes averaged 17.25 ms before trimming and 16.90 ms
after it, with 569 of 810 frames above 16.67 ms in the latter run.
The previous, sparser hills measured 15.90 ms in a separate run.
Another compiler process was active during these new measurements.
Treat these timings as observations under load.

### Shrub attachments and distance checks

The indexed geometry test checks 220 leaders on a mature shrub and 72
on young growth. It compares all four surviving corners of each shoot
to its detailed counterpart and checks the distance from the textured
stem to the twig tip. The static 2 mm camera steps at 5, 6, 7, 8 and
9 m changed central RGB by 1.360, 1.165, 0.983, 0.849 and 0.747 levels
out of 255. Returning the wind to its original setting restored all
three views within the four-level threshold.

On the 2.65 m close-up, rejecting out-of-frustum or out-of-range
roots inside each shrub batch reduced the submitted triangle count
from 905,567 to 865,681 and increased draws from 910 to 917. Two of
2,073,600 pixels changed by more than one level compared with the
untrimmed interior. The other two views matched exactly. The new
templates increased resident mesh and instance buffers by 40,464 bytes.

The following two 1080p runs used the GTX 1650 with planar water and
diffuse bounce, without SSR or contact shadows. Each covers 810 moving
frames. The first run followed the full capture suite, the second used
only the standard views and six motion paths. Both exceeded the 60 Hz
budget more often than the preceding meadow run. These are separate
runs and do not isolate the cost of the new geometry.

| Route | Full run mean (ms) | Repeat mean (ms) | Over 16.67 ms, both runs |
| --- | ---: | ---: | ---: |
| River | 16.86 | 16.41 | 157 / 300 |
| Mirror | 17.26 | 16.41 | 158 / 300 |
| Rain | 16.55 | 15.52 | 82 / 300 |
| Woodland | 18.89 | 16.89 | 195 / 240 |
| Understory | 16.15 | 14.40 | 57 / 240 |
| Birch | 17.87 | 15.53 | 130 / 240 |

The separate 2,049-light orbit averaged 39.92 and 40.32 ms. All seven
checkpoints in both runs stayed within one level of the direct mask
path. The final capacity was 2,052 slots.

### Meadow coverage at grazing angles

Far-slope now submits 129 additional patches with 2,064 triangles in
20 additional draws. Resident vertex, index and instance data remained
42,448,600 bytes. The two side-view maps replace two existing layers.
With a fixed camera, stopping the wind changed 306,537 pixels in the
test region by more than four levels. Restoring it restored every
tested pixel within that threshold. On the hillside, a 2 mm camera step
across the 56 and 114 m boundaries changed mean central RGB by 0.063
and 0.014 out of 255 respectively.

The table compares one optimized offscreen run per revision on a GTX
1650 at 1920 × 1080 with planar water and diffuse bounce, without SSR
or contact shadows. The previous revision used the same tree coverage
tile. The narrow hillside view spends more time shading visible grass.

| View | Previous mean (ms) | With side views (ms) |
| --- | ---: | ---: |
| Far-slope | 7.13 | 8.90 |
| Crosslight | 10.96 | 12.12 |
| Meadow | 13.25 | 13.78 |
| River flight | 14.64 | 15.16 |
| Mirror flight | 14.50 | 14.94 |
| Rain ascent | 14.06 | 14.32 |
| Woodland walk | 15.12 | 15.65 |
| Understory walk | 12.54 | 12.89 |
| Birch arc | 14.05 | 14.33 |

Of the 810 moving frames, seven exceeded 16.67 ms (two over the river,
five on the birch arc). The previous run had none. The slowest frame
took 18.06 ms. These measurements exclude editor UI and presentation.

### Tree and shadow transitions

The ignored GPU test `forest::coverage::tests::complementary_coverage_and_short_range_repeats`
checks the production threshold on all 16,384 texels at seven coverages
from 1/8 to 7/8. At every coverage the two representations covered each
sample exactly once. The test also checks the periodic seam and runs the
old camera and shadow expressions for comparison. The table shows peak
absolute autocorrelation across integer offsets in a ±6 pixel square,
excluding distances below two pixels. Lower values mean less repetition
in that range. These are binary mask measurements, not image quality
scores.

| Coverage | Previous camera | Previous shadow | New shared tile |
| --- | ---: | ---: | ---: |
| 1/8 | 0.1456 | 0.8571 | 0.0686 |
| 1/4 | 0.2478 | 0.8861 | 0.0521 |
| 1/2 | 0.2905 | 0.9287 | 0.0708 |
| 3/4 | 0.2535 | 0.8877 | 0.0645 |
| 7/8 | 0.1552 | 0.8602 | 0.0658 |

In `orbit-30.png` at 1920 × 1080 the brightly lit right crown shows the
change. In a 280 × 320 region starting at (1430, 90), the largest absolute
normalized dot product of high-frequency luminance with a shifted copy
fell from 0.1561 to 0.0754 using the same offset range. This comparison
uses RGB weights (0.2126, 0.7152, 0.0722) on PNG values and subtracts the
mean of the four adjacent pixels. Mean luminance changed from 80.85 to
80.95 out of 255. This is one local check of the diagonal artifact.
Visible grain remains, especially against a dark background.

In one offscreen 1920 × 1080 run all 810 frames across the six
daylight routes finished within 16.67 ms, with a maximum of 16.50 ms
on the birch arc. The rain ascent averaged 14.06 ms with 14.94 ms p95.
The 11 camera steps of 2 mm in `--lod-check` changed the central region
by 0.063–1.549 RGB levels on average. These are warm rendering times
without game simulation, editor or presentation.

In a GTX 1650 repeat, 1,029 active lamps took 25.19 ms compared with
25.26 ms previously. The 2,049-light camera move took 36.65 ms on average
compared with 36.19 ms previously, with 39.68 ms p95. All seven direct
mask comparisons stayed within one RGB level.

### Perspective light culling and camera motion

This comparison keeps the two-sided foliage response enabled. The
GTX 1650 rendered offscreen at 1920 × 1080 with planar water, eight
warmups and 32 synchronized samples in each fixed view. Counts below
cover cell references across the full grid, including cells hidden by
geometry. They are not counts of fragment evaluations.

| View | Lights | Mask references | Retained | Before (ms) | After (ms) | After p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Path | 257 | 45,385 | 33,545 | 22.30 | 21.67 | 21.97 |
| Branch | 257 | 56,202 | 44,147 | 22.06 | 21.64 | 21.93 |
| Bend | 257 | 46,991 | 35,605 | 19.27 | 18.98 | 19.26 |
| Bend | 1,029 | 205,751 | 152,761 | 35.93 | 25.26 | 25.52 |

The largest reduction comes from retaining compact lists on page 33.
An earlier version walked every page at this count. Removing only lamp
1,029 still changed 557,476 pixels by over two levels. Of the 22 shared
lamp test PNGs, 20 matched the previous version byte for byte. The other
two differed by at most one colour level. Seven additional images
exercise the camera move with 2,049 scene lights, including four fixed
sources. Frustum culling still applies, so individual frames can have
fewer active emitters. Lists fit in all 90 frames and peaked at 397,128
references. The mean was 36.19 ms, p95 was 37.92 ms and the slowest
frame took 40.32 ms. No channel drifted by more than one level in the
seven paired comparisons with direct masks. The animation loop updates
transforms before timing each submission. This workload still exceeds
the 16.67 ms target.

### Local lights through foliage before cell refinement

The same point or spot in slots 1, 5, 129 and 1,029 produced no pixels
differing from slot 1 by more than two RGB levels in any of four views
on a GTX 1650 at both 1280 × 720 and 1920 × 1080. The comparison uses
one emitting lamp at a time, fixed weather and poses, planar water and
diffuse bounce on, contact shadows and screen-space reflections off.

| 1080p view | Source | Pixels changed by transmission (>2 levels) | Mean central RGB change (/255) |
| --- | --- | ---: | ---: |
| Fern | Point | 266,531 | 5.711 |
| Blade | Spot | 222,233 | 6.929 |
| Twig | Point | 870,130 | 19.412 |
| Meadow | Spot | 500,377 | 6.011 |

In a separate 1080p stress run with 257 simultaneous lights, the new
response added 0.59–1.41 ms per frame over the previous implementation.
These are synchronized offscreen timings with the same warmup and
sampling as the earlier table below.

| View | Previous (ms) | Current (ms) | Current p95 (ms) | Moving lamps mean / p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| Path | 20.91 | 22.30 | 22.77 | 22.08 / 22.55 |
| Branch | 20.65 | 22.06 | 22.52 | 21.87 / 22.41 |
| Bend | 18.68 | 19.27 | 19.44 | 19.46 / 19.83 |

At Bend, 1,029 active lamps took 35.93 ms per frame (p95 36.25 ms).
Dropping only the last lamp affected 557,476 pixels by over two levels.
Changing just the traversal path with 772 zero-colour lights as a control
changed no pixel by more than one level.

The six daylight camera paths met 16.67 ms on 809 of 810 frames in
one run. Birch arc peaked at 17.43 ms. These paths do not include the
dusk lamp arrays. Of the 225 regression PNGs, 161 matched exactly and
63 differed by at most one RGB level. Only the Saplings capture with
lamp 129 enabled changed by more than that. These results exclude
startup, editor UI, simulation and presentation.

### Dynamic lighting on the woodland paths before leaf transmission

The three dusk cameras keep their positions and light layouts from the
previous version. The GTX 1650 test used 1920 × 1080 offscreen, eight
warmup frames and 32 measured frames per fixed configuration with planar
water enabled. All 12 PNGs with 4, 33, 129 and 257 emitters matched the
previous version byte for byte. The table shows synchronized times for
257 lights, including CPU preparation and drawing. The separate GPU
columns cover only the main scene pass and show its moving average.

| View | Frame before (ms) | Frame after (ms) | GPU before (ms) | GPU after (ms) | Moving lamps mean / p95 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Path | 26.14 | 20.91 | 20.72 | 15.71 | 20.79 / 21.26 |
| Branch | 25.33 | 20.65 | 17.67 | 13.18 | 20.61 / 21.03 |
| Bend | 22.29 | 18.68 | 13.16 | 9.88 | 18.97 / 19.73 |

With 257 lamps the frame time fell by 16–20%. All three views still
exceed the 16.67 ms target at that load. The main view now splits woody
surfaces from boughs and draws the distant silhouettes separately even
with active lights. This adds two pipeline variants and extra draws for
near trees. The number of shadow-casting lamp slots is unchanged.

At Bend the control with 1,029 emitters grew capacity from 260 to 2,052
slots. Only 257 emitted light. The other 772 had zero colour and exercised
the switch from cell lists to direct page traversal. No RGB channel changed
by more than one level. Returning to 257 and then four lights restored
their respective reference views. The timing table covers only the
257 emitting lamps.

A separate stress capture with all 1,029 lamps emitting took 34.23 ms
per frame (p95 34.53 ms). Lamp 1,029 was deliberately placed one metre
ahead of the camera to light nearby leaves. Removing only this lamp
changed 576,540 pixels by more than two RGB levels. Its page was
therefore visible in the final image. In a separate daylight regression
against the previous build, 182 of 225 PNGs were byte-identical.
The remaining frames differed by at most one RGB level.

### Planar reflections and forest draw costs

The renderer keeps the main view's woody shader active for tree and
shrub batches interleaved with ground cover in later cells. The planar
view has separate shaders for the terrain, woody vegetation and distant
silhouettes. All three still cut geometry at the water plane. Distant
silhouettes wait until terrain has written depth. The solar shadow maps
use a depth-only pipeline for solid terrain and stones while foliage
retains its coverage test and the first cascade's leaf transitions.
There are four additional pipelines per forest renderer, with no new
render targets, texture layers or mesh buffers.

At 1920 × 1080 on the GTX 1650, the 17 fixed viewpoints kept identical
main-view draw counts and triangle counts. The table averages the GPU
timestamps after warmup. The mirror row covers only the 15 viewpoints
where the planar pass ran. The full frame uses synchronized wall time.

| Measurement | Before (ms) | After (ms) |
| --- | ---: | ---: |
| Reflected geometry | 1.253 | 0.977 |
| Main 3D scene | 7.233 | 6.935 |
| Sun shadow maps | 2.315 | 2.232 |
| Full frame | 15.058 | 14.572 |

The 17 fixed images differed by at most one channel level out of 255.
In a separate comparison with the previous build across 225 captures
including diagnostic modes, 118 PNGs matched byte for byte. Of
466,560,000 pixels, 64 changed by more than one level in any RGB channel.
The maximum difference was 19 in Drops.

Across four runs on each of six paths the weighted mean went from
14.56 to 14.10 ms. With sun and planar water, 3,237 of 3,240 moving
frames finished in 16.67 ms, up from 3,231. Two overruns were on the
river bend and one was on the understory walk (19.23 ms). The previous
29.93 ms spike over the water did not recur. Its cause is still unknown.
These are offscreen renderer timings without editor UI, game logic,
presentation or additional local lights.

| Moving path | Mean before (ms) | Mean after (ms) | Highest p95 after (ms) |
| --- | ---: | ---: | ---: |
| River bend | 14.99 | 14.55 | 16.03 |
| Mirror flight | 15.08 | 14.44 | 15.35 |
| Rain ascent | 14.62 | 13.94 | 15.15 |
| Woodland walk | 15.43 | 15.02 | 15.68 |
| Understory walk | 12.79 | 12.48 | 13.99 |
| Birch arc | 14.22 | 14.04 | 16.14 |

A separate run with 257 active local lights grew the buffer to 260
slots. Path, Branch and Bend took 26.14, 25.33 and 22.29 ms respectively.
Each returned to its four-light reference when the extras were removed.

### Bramble blades, blossoms and retained water

The GTX 1650 test used 1920 × 1080 with planar water. Two colour
sheets and one packed normal sheet added about 4 MiB. The shared mesh
grew by 22,392 bytes. Woodland kept its 789 main draws and submitted
1,040,237 triangles, an increase of 7,920 for 24 close clumps. Golden
used the same 579,855 triangles as before. No detailed bramble was
within eight metres of that camera.

| View | Mean (ms) | p95 (ms) | Wet centre change / 255 |
| --- | ---: | ---: | ---: |
| Bramble | 7.63 | 7.81 | 4.045 |
| Shoot | 8.21 | 8.41 | 3.651 |
| Brake | 12.12 | 12.38 | 4.324 |
| Blossom | 4.32 | 4.41 | 3.614 |

At fixed time with falling particles off, the Blossom normal pass
changed in 48,506 pixels by more than eight levels. No changes over
one level remained after drying. Comparing the same wet captures
with the preceding build that only had a smooth water film, the beads
changed 58,671 pixels on Blossom and 456 on Brake. The four dry
captures were identical. The 2 mm step at the 8 m mesh boundary
changed the centre crop by 1.518/255 with nine detailed plants
before the step and eight after.

A dedicated primary bramble pipeline skips flower and bead calculations
for grass and terrain, preserving draw order. Reflections, shadow
casters and SSR still use the shared paths. Out of 225 renderer PNG
pairs before and after the pipeline split, 219 were byte-identical.
The remaining six differed by at most one level in 35 to 96 pixels.

Across four runs, the split reduced the mean of the four River
averages from 15.33 to 14.99 ms. The preceding version with the
original brambles averaged 14.88 ms. The final six moving paths stayed
within 16.67 ms for 3,231 of 3,240 frames. The largest outlier was
29.93 ms on Mirror flight. Fixed Ridge reached 18.07 ms p95. These
offscreen measurements exclude editor UI and local lamps.

| Path | Mean range (ms) | p95 range (ms) | Frames over 16.67 ms |
| --- | ---: | ---: | ---: |
| River | 14.95–15.06 | 15.99–16.10 | 0 / 600 |
| Mirror flight | 14.96–15.15 | 15.74–15.96 | 5 / 600 |
| Rain ascent | 14.55–14.72 | 15.66–15.80 | 0 / 600 |
| Woodland walk | 15.33–15.61 | 15.73–16.08 | 3 / 480 |
| Understory walk | 12.75–12.84 | 14.42–14.55 | 0 / 480 |
| Birch arc | 14.15–14.30 | 16.25–16.56 | 1 / 480 |

### Relighting close shoots

On a GTX 1650 at 1920 × 1080 the three close views used the same six
atlas layers as the paired colour and normal captures. Twigs submitted
247,999 triangles in 165 draws both times. The packed maps replace two
filtered lookups with one per surviving shoot fragment. Geometry and
instance buffers stayed at 42,426,208 bytes.

| View | Prior mean (ms) | Packed mean (ms) | Packed p95 (ms) | Reversed sun, absolute RGB change / 255 |
| --- | ---: | ---: | ---: | ---: |
| Underleaf | 10.92 | 10.99 | 11.25 | 21.655 |
| Twigs | 10.02 | 10.04 | 10.22 | 22.252 |
| Sideleaf | 9.59 | 9.68 | 9.83 | 21.894 |

The mean changes are below 0.1 ms in these captures. Reversing the sun
left normal output and unlit geometry unchanged to four decimal places.
Resetting wind and sunlight restored the shaded images. The shaded
Golden, Meander and Ridge views matched the previous captures pixel
for pixel. At very shallow angles individual stems can still become
subpixel and disappear.

Four runs of six moving paths with planar water and no local lamps
stayed within 16.67 ms for 3,237 of 3,240 frames. The slowest moving
frame was 16.71 ms. The fixed Ridge view reached 18.09 ms p95.

| Path | Mean range (ms) | p95 range (ms) | Frames over 16.67 ms |
| --- | ---: | ---: | ---: |
| River | 14.85–14.92 | 15.78–16.03 | 0 / 600 |
| Mirror flight | 14.82–14.96 | 15.60–15.71 | 0 / 600 |
| Rain ascent | 14.46–14.56 | 15.57–15.70 | 0 / 600 |
| Woodland walk | 15.34–15.43 | 15.81–15.91 | 0 / 480 |
| Understory walk | 12.64–12.86 | 14.35–14.54 | 0 / 480 |
| Birch arc | 14.13–14.20 | 16.25–16.45 | 3 / 480 |

In the Saplings control, enabling lamp 129 changed 1,058,574 pixels.
Capacity grew from 36 to 68 and then 132. The separate dusk test with
257 active lamps reached 260 slots. Path, Branch and Bend averaged
26.61, 25.51 and 22.63 ms respectively. Returning to four lamps kept
the allocation and restored all three reference images within tolerance.

### Shingle bars and turf banks

With seed 31415, the bed has 1,496 stones (82,572 triangles) including
650 small fragments. Of the 116 five-metre stretches on the two banks
between z = −145 and 145 m, 29 contained no stones and 48 contained at
least ten. At the mean waterline, 196 rocks produced contacts. The packed
grid used 287,264 bytes and at most seven records per one-metre cell.
Forest geometry and instance buffers rose by 469,216 bytes to 42,426,208
bytes. Plant and rock imprints share the same texture.

On the GTX 1650 at 1080p, Turf, Lip, Spit and Shingle averaged 13.31,
12.80, 12.17 and 11.41 ms respectively. Rebuilding Shingle with seed 0
changed the centre crop by 23.339/255 and gave 238 contacts. Returning
to 31415 reproduced the original image exactly. The waterline test
found no bright streak in the shaded strip.

Four runs of the six moving paths stayed within 16.67 ms for 3,235
of 3,240 frames. The slowest frame was 20.86 ms. The fixed Ridge view
reached 17.97 ms p95. These runs used planar reflections and no local
lamps. They exclude editor and gameplay overhead.

| Path | Mean range (ms) | p95 range (ms) | Frames over 16.67 ms |
| --- | ---: | ---: | ---: |
| River | 14.82–14.97 | 15.77–16.05 | 1 / 600 |
| Mirror flight | 14.81–14.92 | 15.49–15.82 | 2 / 600 |
| Rain ascent | 14.45–14.54 | 15.57–15.68 | 0 / 600 |
| Woodland walk | 15.17–15.20 | 15.52–15.66 | 0 / 480 |
| Understory walk | 12.60–12.87 | 14.19–14.44 | 1 / 480 |
| Birch arc | 13.89–14.01 | 16.12–16.28 | 1 / 480 |

### Bramble patches

On a GTX 1650 at 1920 × 1080 with planar water, the three close views
Bramble, Shoot and Brake averaged 7.41, 8.02 and 11.99 ms. Disabling
and restoring the wind restored each centre crop within the four-code
threshold. Mean absolute RGB differences for a 2 mm step across 4.5,
7.96, 8 and 44 m were 0.760, 0.938, 0.932 and 0.078 out of 255.

The sample contains 138,134 clumps. The Woodland view submitted 103,
including 24 near the camera. This added 45,612 triangles and 27 draws
to that view. Forest geometry and instance buffers rose from 37,444,256
to 41,956,992 bytes. The leaves share the existing shrub texture.

Four release runs of the six moving paths yielded 3,238 of 3,240 frames
within 16.67 ms. The two longer frames (16.71 and 17.06 ms) were both
on Birch arc. The separate fixed Ridge reached 18.32 ms p95. These
offscreen measurements exclude local lamps and the editor.

| Path | Mean range (ms) | p95 range (ms) |
| --- | ---: | ---: |
| River | 14.78–14.85 | 15.77–15.83 |
| Mirror flight | 14.72–14.81 | 15.42–15.63 |
| Rain ascent | 14.41–14.51 | 15.42–15.63 |
| Woodland walk | 15.10–15.18 | 15.47–15.62 |
| Understory walk | 12.56–12.63 | 14.05–14.39 |
| Birch arc | 13.85–13.96 | 16.08–16.33 |

A separate `--1080p --lamps-only --profile` run with 257 active lamps
grew capacity to 260. Path, Branch and Bend averaged 26.13, 25.36 and
22.44 ms per frame respectively. After dropping back to four lamps each
image matched its four-light reference within the comparison threshold.

### Reflections at the waterline

Four optimized offscreen runs at 1920 × 1080 on the GTX 1650 used
planar water, mist, Medium clouds and diffuse bounce. Local lamps,
SSR and contact occlusion were off. Times include GPU completion and
exclude presentation, simulation, editor UI and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 14.54–14.64 | 15.54–15.91 | 16.52 | 0 / 600 |
| Rain ascent | 14.28–14.49 | 15.41–15.82 | 16.23 | 0 / 600 |
| Mirror flight | 14.47–14.68 | 15.23–15.86 | 22.81 | 1 / 600 |
| Woodland walk | 14.75–14.85 | 15.11–15.51 | 16.89 | 1 / 480 |
| Understory walk | 12.11–12.25 | 13.69–13.78 | 14.24 | 0 / 480 |
| Birch arc | 13.73–13.84 | 15.77–15.90 | 16.36 | 0 / 480 |

The two longest frames occurred at Mirror flight frame 49 on run four
and Woodland walk frame 42 on run one. The separate 150-frame Mirror
flight control with `--no-parallax` averaged 14.62 ms with p95 15.36 ms.
That lies inside the measured range with the new lookup. Both variants
use the refined solar shadow near the glint.

In Waterline, the 500 × 170 region at (800, 440) includes the bank's
reflection and moving sky. Its mean display luma fell from 155.49 to
100.49 out of 255, while the standard deviation rose from 22.33 to
29.75. In Surface, the 650 × 140 patch at (620, 400) became darker
with lower deviation (17.09 to 14.50). Values use Rec. 709 weights
on the saved RGB channels. The comparison holds the weather, camera,
animation time and exposure fixed.

The longest bright streak on the shaded bank in Waterline fell from 59
pixels during development to zero with the grazing depth check. The
final check also measured zero at 1280 × 720. Switching the lookup off
and back restored all eight frames exactly at 1080p and within one step
per channel at 720p. With planar water disabled at 720p all eight views
matched within the three-step threshold. The 1080p Waterline centre
changed by 0.0251 out of 255 for a 20 µs water clock step and 6.7532
for 35 ms with the rest of the scene frozen.

### Local illumination through the forest

At 1920 × 1080 on the GTX 1650 the primary scene pass took the following
GPU times with 257 emitters. Each column uses the same camera, geometry,
light positions, animation phase and render settings. Figures are smoothed
GPU timestamps for this pass alone, after eight warm-up and 32 measured
frames in each test build. All three builds include late sky drawing.

| View | Screen masks only | With depth masks | Depth masks and separate grass and terrain shaders |
|---|---:|---:|---:|
| Path | 34.05 ms | 21.88 ms | 20.30 ms |
| Branch | 30.74 ms | 18.73 ms | 17.48 ms |
| Bend | 22.38 ms | 13.92 ms | 13.36 ms |

All 12 saved images from the first and last columns matched byte for
byte. Filtering cannot save work on lights that all reach the same
surface. The stand-alone test keeps the first four lights on when it
removes the rest. No residual difference above two levels per channel
was detected.

A separate optimized run with 257 emitters gave the following full
frame times including GPU completion. The light buffer grew to 260
slots and stayed at that capacity when the light count returned to
four. Only the original four slots are eligible for local shadows,
volumetrics and the planar reflection pass.

| View | Mean ms | p95 ms | Pixels changed vs four emitters |
|---|---:|---:|---:|
| Path | 25.73 | 26.30 | 1,034,961 |
| Branch | 25.27 | 25.52 | 853,000 |
| Bend | 22.12 | 22.32 | 634,033 |

Four optimized offscreen runs at 1920 × 1080 on the same GPU used the
same five routes and settings as the cloud tests below. These routes
have no local emitters. They measure the effect of drawing the sky
late and splitting the forest shaders. No timings include presentation,
simulation, editor UI or image export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 14.24–14.69 | 15.17–15.88 | 16.27 | 0 / 600 |
| Rain ascent | 14.48–15.00 | 15.72–18.44 | 18.87 | 35 / 600 |
| Woodland walk | 14.61–14.77 | 14.94–15.14 | 15.41 | 0 / 480 |
| Understory walk | 11.97–12.24 | 13.69–13.87 | 14.76 | 0 / 480 |
| Birch arc | 13.77–14.23 | 15.86–16.05 | 16.61 | 0 / 480 |

35 of 2,640 moving frames exceeded the budget, down from 57. All 35
occurred on Rain Ascent. The fixed Ridge averaged 15.64–15.72 ms,
with a worst p95 of 17.75 ms. Of 196 images compared to the cloud
build, 145 matched byte for byte and the largest channel difference
in the rest was one out of 255. The separate sky order test found
no changed pixels in four views with SSR both enabled and disabled.

### Cloud edges and camera motion

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist, Medium clouds and diffuse bounce. Local lamps,
SSR and contact occlusion were off on timed routes. The times include
GPU completion and exclude presentation, simulation, editor UI and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 15.38–15.47 | 16.31–16.48 | 17.35 | 8 / 600 |
| Rain ascent | 15.12–15.67 | 16.35–18.11 | 20.49 | 30 / 600 |
| Woodland walk | 15.78–15.88 | 16.12–16.29 | 16.96 | 2 / 480 |
| Understory walk | 13.11–13.27 | 14.74–14.94 | 15.39 | 0 / 480 |
| Birch arc | 14.31–14.45 | 16.54–16.64 | 17.40 | 17 / 480 |

The moving runs missed 57 frames out of 2,640, previously 34. Three
runs slowed down at the start of Rain Ascent. Its first pose (Meander)
averaged 14.85 ms when measured separately. The fixed Ridge averaged
16.58–16.84 ms, with a worst p95 of 19.45 ms.

The table below gives mean absolute RGB differences out of 255 for
the top third of each frame. The camera moves vertically with the
weather clock frozen. The other comparisons keep the camera fixed.

| View | 10 cm lift before | 10 cm lift now | 1/60 s wind | 18 s wind | Wind wrap | Medium vs Ultra |
|---|---:|---:|---:|---:|---:|---:|
| Fair Weather | 0.2401 | 0.0419 | 0.0250 | 7.359 | 0.0050 | 1.417 |
| Sunbreak | 0.1791 | 0.0327 | 0.0242 | 6.627 | 0.0062 | 1.628 |

The sky returned to the original pixels after switching clouds off
and back on. In the separate Sky view, half-resolution integration
differed from full-resolution Medium by 0.255 out of 255, previously
0.114. The finer structure increases spatial error. In Sunbreak with
rain visible, 6.7% of the upper 360 rows (first 1,904 columns) reached
both red ≥ 250 and green ≥ 235, previously 27.5%. This comparison
tracks the area of bright warm highlights after tone mapping.

### Trees on the summit

Four optimized offscreen runs at 1920 × 1080 on a GTX 1650 used
planar reflections, mist and diffuse bounce. Local lamps, SSR and
contact occlusion were disabled on these routes. The timings include
GPU completion and exclude presentation, simulation, editor UI and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 15.22–15.35 | 16.22–16.54 | 17.44 | 6 / 600 |
| Rain ascent | 14.99–15.15 | 16.19–16.40 | 16.63 | 0 / 600 |
| Woodland walk | 15.80–15.89 | 16.10–16.32 | 16.62 | 0 / 480 |
| Understory walk | 13.10–13.28 | 14.79–14.94 | 15.77 | 0 / 480 |
| Birch arc | 14.33–14.51 | 16.55–16.96 | 29.43 | 28 / 480 |

The fixed Ridge took 16.22–17.58 ms on average, with p95 reaching
29.59 ms in one run. Ascent took 15.72 ms, previously 15.49 ms.
Forest submissions in Ascent fell from 498 to 454 draws and from
396,479 to 377,643 triangles. The additional index range costs 24 bytes.

In Summit at 430 m the main pass submitted 2,745 trees, up from 1,936.
Of these, 833 used the simplified silhouette. The forest took 131 draws
and 111,351 triangles, previously 142 and 109,973. These counts include
occluded instances. Summit averaged 11.18 ms. Across all three close
views, the central RGB difference between 430 and 500 m was zero.
At 180 m the difference from 500 m was 3.088 out of 255 in Summit,
previously 15.834. Switching a cell of 20 trees at 281.2268 m changed
full-frame RGB by 0.00060 out of 255 on average.

The separate forest lamp check grew capacity from 36 to 68 to 132.
The first 128 lights were dark. Adding light 129 changed 1,036,689
pixels, and removing it restored the image with no residual difference.

### Light through rain across the valley

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist and diffuse bounce. Local lamps, SSR and contact
occlusion were off on the timed paths. Times include GPU completion
and exclude presentation, simulation, editor UI and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 15.09–15.26 | 16.08–16.25 | 16.84 | 4 / 600 |
| Rain ascent | 14.65–14.86 | 15.86–16.02 | 16.38 | 0 / 600 |
| Woodland walk | 15.78–15.90 | 16.06–16.27 | 16.62 | 0 / 480 |
| Understory walk | 12.99–13.10 | 14.69–14.82 | 15.27 | 0 / 480 |
| Birch arc | 14.14–14.40 | 16.38–16.65 | 16.88 | 11 / 480 |

The fixed Ridge averaged 16.40–16.62 ms and reached 18.90 ms p95.
Valley took 11.05 ms, previously 10.95 ms, with identical draw and
triangle counts. The new 11 layers add 1,548,800 bytes of texture
storage before driver padding. A separate GPU timestamp run measured
0.17–0.18 ms for the full canopy scattering pass across five rain views.

In High Rain, mean absolute green-channel difference between pixels
16 pixels apart horizontally increased from 1.978 to 7.007 out of 255.
The measurement covers the middle third in height and the central two
thirds in width. For Hills Rain the same measurement changed from
6.553 to 13.185 and for Sunshower from 11.760 to 11.617. This checks
local contrast in the reference views. It does not measure realism.

With illumination off the centre of High Rain was black. Raising mist
from zero to 0.0001 changed centre RGB by less than 0.001 out of 255.
The 3D texture test checked 208 distances including positions 1 mm to
either side of the join. Ascent revealed a bare patch above the treeline
that the subsequent distance change addresses.

### Adaptive hill coverage

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist and diffuse bounce. Local lamps, SSR and contact
occlusion were off on the timed paths. Timings include GPU completion
and exclude presentation, simulation, editor UI and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 15.09–15.21 | 16.06–16.39 | 17.02 | 6 / 600 |
| Woodland walk | 15.75–15.84 | 16.11–16.25 | 16.61 | 0 / 480 |
| Understory walk | 12.92–13.30 | 14.47–14.97 | 15.84 | 0 / 480 |
| Birch arc | 14.09–14.41 | 16.31–16.84 | 17.58 | 13 / 480 |

Valley averaged 10.95 ms, previously 10.14 ms. It submitted 261,363
triangles, up from 224,769, with 351 forest draws in both measurements.
The fixed Ridge averaged 16.30–16.38 ms and reached 18.77 ms p95.
The forest vertex, index and instance buffers together fell from
38,609,056 to 37,444,232 bytes. This count excludes textures and driver
overhead. The three hill maps reuse existing atlas layers.

The six range views averaged 6.27–10.03 ms. In Foothills, North Rim
and East Rim, reversing the sun changed the visibility channel by more
than 12 levels at 1,176,091, 1,000,566 and 1,835,504 backdrop pixels.
Restoring the original sun left no sampled pixels outside tolerance.
Mean absolute RGB changes in normal view were 0.098–0.444 out of 255
on a 2 mm step and 6.421–11.477 on a 25 cm step. Disabling the hills
in Valley changed 335,268 pixels, all outside the bottom quarter.
The tests sample specific viewpoints. They cannot rule out every
transition artifact in motion.

### Distant crown lighting

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist and bounce. These measurements include GPU completion
and exclude presentation, simulation, editor UI and export. Local lamps,
SSR and contact occlusion were off on the timed paths.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 14.86–14.97 | 15.81–16.03 | 16.50 | 0 / 600 |
| Woodland walk | 15.55–15.70 | 15.93–16.21 | 16.77 | 1 / 480 |
| Understory walk | 12.84–12.94 | 14.37–14.63 | 15.17 | 0 / 480 |
| Birch arc | 13.94–14.05 | 16.20–16.32 | 16.72 | 1 / 480 |

The fixed Ridge averaged 15.67–15.81 ms and reached 18.20 ms p95.
It submitted 4,941 trees in a scene with 493 main forest draws.
The triangle count rose from 329,877 to 376,747. The template buffers
grew by 504 bytes. The five additional atlas layers use about 6.67 MiB
before driver padding. The three new views averaged 10.68–14.40 ms.

Reversing the sun changed centre RGB by 13.10–15.45 out of 255 across
those views. Unlit colour and normal drift stayed below 0.001 and the
original shaded frames returned within the measurement tolerance.
A 2 mm step across 94, 100 and 106 m changed centre RGB by 0.109,
0.091 and 0.065 out of 255. Over the whole 94–106 m move, the mean
absolute RGB difference in the central 960 × 540 fell from 20.76 to
18.82. The camera holds the subject at a constant projected height.
Other crowns in the crop still shift with parallax. The following
sections record earlier revisions.

### Woodland ferns

Four offscreen runs on the GTX 1650 at 1920 × 1080 used planar water,
mist and bounce. These measurements include GPU completion and exclude
presentation, simulation, editor UI and export. Local lamps, SSR and
contact occlusion were off on the timed paths.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 15.03–15.17 | 15.94–16.12 | 17.02 | 3 / 600 |
| Woodland walk | 15.75–15.89 | 16.08–16.21 | 16.91 | 2 / 480 |
| Understory walk | 12.83–12.92 | 14.47–14.71 | 15.08 | 0 / 480 |
| Birch arc | 14.09–14.33 | 16.34–16.60 | 17.09 | 10 / 480 |

The fixed Ridge reached 18.32 ms p95. The sample has 72,868 ferns.
Woodland submitted 53 plants including five folded meshes. Compared
with the preceding build its total triangle count fell from 899,926
to 895,510 as the uniform fronds on each grass patch were removed.
Draws rose from 809 to 832 and mean time rose from 14.33 to 14.57 ms.
Reported GPU geometry grew by 2,398,208 bytes. The cutouts reuse the
existing atlas layer.

The five new views averaged 9.80–16.33 ms. The 2 mm probes at 4.5,
7.96, 8 and 44 m changed centre RGB by 0.884, 0.713, 0.757 and 0.082
out of 255. Three folded plants became two across the 8 m step.
Restoring wind restored all five centre crops within the test tolerance.
The separate lamp check observed capacities of 36, 68 and 132 slots.
With the first 128 lights black, the 129th lamp changed 1,036,629 pixels.
Dropping back to four restored the image and kept the larger buffer.

### Riverbank rushes

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist and bounce. These timings include GPU completion,
exclude editor UI, simulation, presentation and frame export, and have
no local lamps, SSR or contact occlusion enabled on the timed paths.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 14.89–14.96 | 15.85–16.01 | 16.49 | 0 / 600 |
| Woodland walk | 15.65–15.73 | 16.01–16.07 | 16.25 | 0 / 480 |
| Understory walk | 12.59–12.69 | 14.27–14.41 | 15.05 | 0 / 480 |
| Birch arc | 14.02–14.17 | 16.20–16.32 | 16.67 | 1 / 480 |

The separate stationary Ridge reached 18.42 ms p95. The four new
shoreline views averaged 13.54–13.82 ms. A 2 mm step across 8, 10.5,
14.5, 31 and 56 m changed the centre RGB by 0.427, 0.282, 0.160, 0.066
and 0.066 out of 255. Restoring wind restored all four images within
the test tolerance. Existing main-view batches still submit the new
folds and additional sedge segments. In Reeds the count stayed at 794
draws and rose from 668,602 to 683,941 triangles. Its mean increased
from 14.83 to 15.32 ms compared with the previous fixed-view run.
The atlas layer and root map add about 3.51 MiB before driver padding.
The estimates below document earlier revisions.

### River current and reflection edges

Four optimized GTX 1650 runs at 1920 × 1080 with planar water, mist
and bounce, without local lamps, SSR or contact occlusion, produced
these offscreen frame times. The stationary Ridge reached 18.32 ms p95.
The runs omit UI, simulation, presentation and frame export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 1/60 s |
|---|---:|---:|---:|---:|
| River | 14.66–14.89 | 15.54–15.99 | 16.85 | 2 / 600 |
| Woodland walk | 15.61–15.78 | 15.98–16.18 | 16.47 | 0 / 480 |
| Understory walk | 12.53–12.66 | 14.24–14.61 | 15.00 | 0 / 480 |
| Birch arc | 13.97–14.16 | 16.16–16.48 | 16.97 | 2 / 480 |

Separate fixed-camera runs used `--1080p --current-only` in the order
off, on, on, off with `--no-current` for the two controls. The wider
reflection projection stayed enabled throughout. The mean for Surface
went from 13.93 to 13.54 ms, Sweep from 13.59 to 13.36 ms and River
from 14.50 to 14.41 ms. These small differences are hardware-specific.

Across four phase boundaries the mean absolute centre RGB change was
0.0072–0.0082/255 over 20 µs, versus 2.173–2.871/255 over the next
35 ms. The current toggle restored all twelve views to within one code
value per channel. A separate 1280 × 720 run with `--no-planar` passed
the same checks for the six standard current views. With the forest
lamp probe the buffer grew from 36 to 68 to 132 slots. Lamp 129 alone
changed 1,029,184 pixels on Saplings. Removing it restored the image.

### Growth at the forest edge

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used
planar water, mist and diffuse bounce. Local lamps, SSR and contact
occlusion were disabled on the timed paths. Times include submission
and GPU completion. They exclude editor, gameplay, presentation and
frame export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.79–14.91 | 15.86–15.94 | 16.49 | 0 / 600 |
| Woodland walk | 15.60–15.71 | 15.96–16.04 | 16.37 | 0 / 480 |
| Understory walk | 12.48–12.59 | 14.26–14.43 | 14.79 | 0 / 480 |
| Birch arc | 14.04–14.16 | 16.13–16.34 | 16.52 | 0 / 480 |

All 2,040 moving samples stayed within 1/60 s. Headroom is small and
the separate stationary Ridge view reached 18.38 ms p95. The Banks,
Stand and Clearing views averaged 14.90, 14.43 and 14.65 ms. The density
change on Stand moved the centre by 12.840/255 with zero measured drift
after restoration. The forest still has 21,532 trees and 36,201,668
bytes of resident vertex, index and instance data. In the separate
light check, only the 129th lamp had nonzero colour. It changed
1,029,184 pixels on Saplings and none remained changed after removal.

### Directional leaf transmission

Four optimized offscreen runs at 1920 × 1080 on the GTX 1650 used
the same configuration as the crown and shadow runs below. The new
lighting uses the existing buffers, texture reads and draw calls.
It adds arithmetic in the vertex and fragment shaders. These timings
include the new grazing-angle coverage filter.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.82–15.01 | 15.91–16.16 | 16.68 | 1 / 600 |
| Woodland walk | 15.58–15.69 | 15.99–16.26 | 16.53 | 0 / 480 |
| Understory walk | 12.54–12.64 | 14.25–14.36 | 14.99 | 0 / 480 |
| Birch arc | 14.12–14.21 | 16.17–16.33 | 16.53 | 0 / 480 |

The only miss across those paths was frame 7 on the river. Separately,
the stationary Ridge view reached 18.70 ms p95 on one repeat. The
moving samples leave little headroom for gameplay. The 129-light check
runs separately from the performance tests.

In the frozen Woodland pair, 209,544 pixels brightened and 191,393
darkened by at least four levels of 8-bit luma, using RGB weights
54, 183 and 19 divided by 256. Crownlight changed 942,104 pixels by
more than three levels in at least one colour channel. Restoring the
lighting left no pixels beyond one level in any of the ten pairs.
The centre of the shadow diagnostic was unchanged with transmission
on and off. With bounce disabled, reversing the horizontal component
of sunlight left the centre of the indirect diagnostic unchanged too.

### Crown and shadow rendering

The eight viewing orders of each near tree now share a boundary between
wood and leaf clusters. In a sunlit single-target main view the renderer
draws the wood and clusters consecutively with separate shaders. Within
each group the triangles keep their front-to-back order. Local lamps,
mirrors, shadow views and multiple render targets retain one draw per
ordered range. The mesh contains the same triangles. In the shadow pass,
the vertex shader selects the cutout layer once per vertex and sends
only the UV, material tag and fade with the position. The material tag
distinguishes distant silhouettes so their coverage threshold is unchanged.

At birch frame 44, the main GPU pass went from 9.69 to 9.21 ms and
the sun shadow pass from 3.13 to 2.90 ms. Main forest draws rose from
657 to 729 while triangle count stayed at 850,527. Triangle counts
matched in all 12 fixed views. These measurements use `--hotspots-only`
with `--profile` and the optimized build before and after the change.

Four optimized offscreen runs on the GTX 1650 at 1920 × 1080 used the
same conditions as the flowering grass runs below. The moving paths
include planar water where visible, mist and diffuse bounce. Local
lamps, SSR and screen-space contact occlusion are off. Times include
submission and GPU completion, excluding gameplay, editor, presentation
and PNG export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.68–14.84 | 15.81–16.03 | 16.90 | 1 / 600 |
| Woodland walk | 15.39–15.67 | 15.90–16.20 | 22.93 | 6 / 480 |
| Understory walk | 12.47–12.52 | 14.06–14.31 | 14.55 | 0 / 480 |
| Birch arc | 14.01–14.14 | 16.07–16.25 | 16.49 | 0 / 480 |

Seven of 2,040 frames exceeded 1/60 s, down from 158. All six woodland
misses occurred in one run. Its slowest frame was 30, which stayed within
budget in all three other runs. The peak is included in the table.
Across the 120 captures, 72 PNGs were byte-identical. At most 32 pixels
in any one 1080p image differed by more than one level in a channel,
with 394 such pixels in total. The largest channel change was 33/255.
The new ordering can change ties where branches and leaves intersect.

### Flowering grass and root contact

The sunlit main pass switches to a dedicated ground-cover shader for
the contiguous patch ranges. It skips woody geometry, bark, gravel and
terrain work. A material range test covers all three patch sizes.
Local lights, water reflections and multiple render targets continue
to use the general material path. On Saplings, changing the lamp count
from 0 to 4, then 65 with black lights produced no visible change at the
test threshold. Capacity grew from 36 to 68 to 132 slots. Lamp 129
changed 1,019,135 pixels. The image returned to baseline on removal.

On the GTX 1650 at 1920 × 1080 the Panicles, Haying and Rise checks
averaged 12.78, 12.95 and 12.44 ms. Turning off wind changed 386,841,
294,065 and 176,302 central pixels. None remained changed after reset.
The five grass transitions measured 0.553, 0.319, 0.180, 0.074 and
0.038 per 255 in mean absolute channel change.

Four optimized offscreen runs used the same conditions as the near
leaf shadow measurements below, including all 21,532 trees, planar
reflections, mist and bounce, without SSR or screen-space contact
occlusion. Timings exclude gameplay, editor, presentation and export.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 15.31–15.47 | 16.45–16.66 | 17.13 | 18 / 600 |
| Woodland walk | 16.12–16.30 | 16.52–16.99 | 17.41 | 38 / 480 |
| Understory walk | 12.73–12.90 | 14.42–14.66 | 15.24 | 0 / 480 |
| Birch arc | 14.62–14.79 | 16.90–17.24 | 18.09 | 102 / 480 |

Across all four paths 158 of 2,040 frames exceeded 1/60 s, up from
130. Cost increased most on the river pass. The birch arc still had
the most misses. The six additional grass layers and the root texture
use approximately 12.5 MiB more GPU memory.

### Near leaf shadows

The optimized main view has separate shaders for scenes without local
lights. Both variants are prepared when loading the forest. The choice
uses the active light count each frame, even when the GPU buffer retains
capacity from a larger scene. Mirrors and multiple render targets keep
their general shader. In the first comparison, all 33 matching captures
remained byte-identical after this change and the consolidation of the
single-map receiver with the first cascade sample.

In the main view, cells centred within 36 m draw vegetation before
the terrain to avoid shading soil behind grass. More distant slopes
still screen out vegetation behind them. At equal depth the drawing
order can affect pixels where stems and soil meet. Across 34 paired
1920 × 1080 captures, at most 195 pixels per frame changed by more
than one channel level. The largest channel change was 44/255.

With the same weather and camera, switching the detailed casters on
changed 78,357–321,317 pixels across the five 1080p views at a threshold
of three channel levels. After restoring the option, no pixels differed
by more than one level. On Saplings the allocated capacity went from 36
to 68 to 132 slots. Lamp 129 changed 1,013,843 pixels. None exceeded
the threshold once the lamp was removed. The test isolates one lamp.
It does not measure the cost of 129 overlapping lights in gameplay.

The following four optimized runs use a GTX 1650 at 1920 × 1080,
21,532 trees, planar water, mist and diffuse bounce. SSR and contact
occlusion were disabled. The paths have no local lamps. The first run
uses the full set of checks including `--dapple-check`. The repeats use
`--1080p --flight --walk --understory-walk --bark-walk`. The timer
covers warm offscreen frame submission and GPU completion, excluding
PNG export, the editor, gameplay and presentation.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.98–15.07 | 16.13–16.22 | 16.87 | 6 / 600 |
| Woodland walk | 16.08–16.16 | 16.46–16.65 | 17.20 | 14 / 480 |
| Understory walk | 12.84–12.93 | 14.42–14.59 | 15.23 | 0 / 480 |
| Birch arc | 14.67–14.81 | 16.99–17.09 | 17.27 | 110 / 480 |

Across these paths 130 of 2,040 frames exceeded 1/60 s, compared with
91 in the previous lower-crown measurements below. In the birch arc
the slowest section remains around frames 40–55, before the river
re-enters the frustum. The re-entry frame took 11.97–12.33 ms.

### Lower crown at grazing angles

The close shoot comparison uses the original camera, weather and time
for all three views. The two new lateral shoots add four triangles to
each leader. They share the original instance and use two additional
512 × 512 texture layers (about 2.67 MiB with mips).

Before the final changes to the stem tips and transmitted light, the
height ordering and frustum test reduced the Woodland main pass from
1,164,800 to 891,686 submitted triangles at the same 771 draws. In
Twigs the count fell from 241,543 to 223,577 at 122 draws. Across
25 pairs of 1080p captures, 18 were byte-identical. The other seven
changed in 1–14 pixels each, with a peak channel difference of 32/255.
These comparisons include the change of submission order inside trees.

With the final stem tips and transmission, the main pass submitted
893,084 triangles in Woodland. The three close views averaged 10.66,
9.92 and 9.68 ms respectively. The wind reset test found no remaining
changed pixels above threshold in their centre crops. At grazing angles,
some thin petioles can still break up against the sky. Individual shoots
use cutouts. These measurements predate the close shoot shadow pass.

The table covers four optimized offscreen runs at 1920 × 1080 on a GTX
1650, with 21,532 trees, planar water, mist and bounce. SSR and contact
occlusion were disabled. This excludes editor, gameplay and presentation.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.78–14.91 | 15.87–16.00 | 16.71 | 1 / 600 |
| Woodland walk | 16.01–16.13 | 16.41–16.53 | 17.03 | 5 / 480 |
| Understory walk | 12.71–12.93 | 14.26–14.55 | 14.68 | 0 / 480 |
| Birch arc | 14.51–14.70 | 16.78–16.98 | 17.28 | 85 / 480 |

### Birch arc and river re-entry

The birch arc turns the camera past the edge of the river's
bounding box. Frame 111 brings the water back into view. Previously,
dropping the water attachments also discarded the compiled pipeline.
In four optimized offscreen runs at 1920 × 1080 on a GTX 1650 this
frame took 294.15–301.95 ms. Keeping compiled pipelines in the renderer
reduced it to 11.46–12.05 ms across four more runs. The first compilation
still took about 300 ms in a separate diagnostic run. A new combination
of format, water type and reflection mode can incur that cost again.

The comparison used 21,532 trees, planar water, mist and diffuse bounce
with SSR and contact occlusion disabled. Of 103 pairs of captures, 102
were byte-identical. In Grove, 89 pixels differed by at most one channel
level out of 255. This isolates the pipeline change before the adjustment
to the bark material. In the four runs with the cache, 62 of 480 frames
of the birch arc still exceeded 16.67 ms, peaking at 17.09 ms.

After the final bark and lichen adjustments, the same four runs gave
the following results. Frame 111 took 11.83–12.51 ms. The fixed Ridge
view reached a p95 of 18.26 ms in one repeat.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.69–14.98 | 15.66–16.12 | 16.83 | 1 / 600 |
| Woodland walk | 15.81–15.91 | 16.12–16.24 | 16.47 | 0 / 480 |
| Understory walk | 12.68–12.93 | 14.37–14.60 | 15.11 | 0 / 480 |
| Birch arc | 14.52–14.75 | 16.79–16.93 | 17.41 | 86 / 480 |

### Wind across the meadow

The main colour pass uses a smaller fragment shader for the first
group of trees and shrubs. At the first other material it switches to
the general shader for the remainder of the view. This keeps terrain
and stone work out of the near foliage shader without reordering draws.
The reflection, shadow and multiple render target passes keep their
existing pipelines.

On the GTX 1650 with the first grass strips, switching to this shader
reduced the mean 1080p woodland walk time from 16.25 to 15.65 ms in
two single runs. In the 90 comparison images, 88 matched byte for byte.
Ridge and Bend 74 differed by one channel level in 47 and 38 pixels
respectively. This comparison predates the changes to the placement
and spacing of the bunches.

After those changes the optimized offscreen run used 21,532 trees,
planar water, mist and bounce at 1920 × 1080. SSR and contact occlusion
were off. The seven standard views averaged 13.72–15.41 ms in the full
run. The first Ridge view reached a p95 of 18.22 ms in a repeat.
The table covers the full run and three repeats with the same settings.

| Moving view | Mean ms | p95 ms | Peak ms | Frames above 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.58–14.74 | 15.68–15.96 | 16.52 | 0 / 600 |
| Woodland walk | 15.66–15.82 | 15.91–16.13 | 17.26 | 1 / 480 |
| Understory walk | 12.57–12.75 | 14.15–14.47 | 15.18 | 0 / 480 |

Showers took 13.84 ms on average, with 573,792 triangles and 661 draws
in the main forest pass. Stems and Terrace averaged 14.24 and 13.30 ms.
In High-grass the wind changed 277,710 central pixels without submitting
any grass patches. Restoring wind restored all three images. The five
2 mm steps across grass detail boundaries gave mean absolute channel
changes of 0.029–0.535 out of 255. Some clusters still look flat across
steep slopes. The timings exclude editor UI and presentation.

### Folded boughs and front-to-back drawing

The optimized example rendered 21,532 planted trees on a GTX 1650 at
1920 × 1080 with planar water, mist and bounce. Screen-space reflections
and contact occlusion were disabled. This excludes the editor UI and
presentation. Wind changed 349,830 central pixels in Poplar, 286,264 in
Canopy and 248,992 in Fringe. Restoring wind restored each view.

| View | Mean ms | p95 ms |
|---|---:|---:|
| Poplar | 12.86 | 13.13 |
| Canopy | 12.69 | 12.91 |
| Fringe | 14.26 | 14.42 |
| Showers | 13.53 | 13.87 |

Showers drew 5,306 trees and 575,522 triangles in the main view.
Compared with the preceding rain run, the same view took 20 more
draws (661 total) and increased resident geometry by 474,336 bytes.
The seven standard views averaged 13.46–15.22 ms per frame, up from
12.60–13.97 ms with the old boughs. In three fresh runs the river
flight averaged 14.38–14.50 ms, the woodland walk 15.58–15.60 ms
and the understory walk 12.25–12.33 ms. Two of 450 flight frames
exceeded 16.67 ms, with a peak of 17.09 ms. Neither walk exceeded
that time in 720 frames combined. The first stationary Ridge view
reached a p95 of 22.41 ms in one run.

A final change kept shoots, near crowns and their transition partners
in insertion order at identical root distances. The rerun matched 80
of 87 PNGs byte for byte. The other seven differed in at most 32 pixels
each. The three moving views averaged 14.42, 15.55 and 12.18 ms
respectively, with no frames above 16.67 ms out of 390. The static
Showers view averaged 13.51 ms. The repeated runs above predate
this last ordering change.

The eleven 2 mm camera steps across tree detail changes had mean
absolute centre-channel differences of 0.076–1.153 out of 255.
This only measures small steps at those distances. It does not test
all angles or rule out flicker during motion.

### Rain and river impact run

The optimized example used a GTX 1650 at 1080p, with planar reflections,
cloud shadows, canopy mist and diffuse bounce. Disabling particles with
`--no-drops` kept the other effects active. The timings are separate
runs so their difference also includes normal variation in frame time.

| View | With particles (ms) | p95 (ms) | Without particles (ms) |
|---|---:|---:|---:|
| Sunshower | 13.29 | 13.57 | 12.79 |
| Drops | 12.11 | 15.21 | 11.11 |
| Downpour | 13.96 | 14.27 | 13.00 |
| Showers | 13.45 | 13.80 | 13.13 |
| Shelter | 13.95 | 14.19 | 13.59 |

In Drops the airborne draw affected 7,349 pixels and the impact draw
affected 6,041. The comparison counts any RGB difference above two
levels in a channel. Advancing the water clock changed the signed
impact contribution by more than three levels in 26,041 channels.
The dry River control and all restored particle settings gave zero
changed pixels. The impact draw made no difference in Shelter.
The same checks passed at 720p and at 1080p without mist or planar water.

| Three 1080p repeat runs | Mean (ms) | p95 (ms) | Peak (ms) | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| Over the river in rain | 14.21–14.57 | 16.03–16.44 | 17.42 | 10 / 450 |
| From the clearing | 14.77–15.11 | 15.08–15.49 | 15.74 | 0 / 360 |
| Through the understory | 11.52–11.85 | 12.86–13.30 | 14.34 | 0 / 360 |

These are synchronized offscreen frames. The flight uses a rain
intensity of 0.56. The sun shower preset uses 0.78 with cloud cover
0.48. The walking paths use the dry scene.

### Meadow detail and wind run

The optimized example on the GTX 1650 at 1080p with planar reflections
and diffuse bounce enabled reported the following timings. The scene
contained 21,532 trees. The geometry buffers used 33,619,388 bytes,
48,384 more than the earlier lighting run. The card atlas stayed the
same size. At Grass the main pass submitted 601,671 triangles in 303
draws, up from 583,831 in 296 draws. The same view averaged 11.39 ms
compared with 11.06 ms in the previous run. These are separate runs.

| Three 1080p repeat runs | Mean (ms) | p95 (ms) | Peak (ms) | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| Over the river | 14.51–14.65 | 16.13–16.84 | 17.85 | 17 / 450 |
| From the clearing | 15.27–15.47 | 15.63–16.06 | 16.33 | 0 / 360 |
| Through the understory | 11.98–12.18 | 13.36–13.56 | 14.58 | 0 / 360 |

The separate run with all image checks also had one 18.78 ms frame
on the understory walk. The tests do not guarantee a 60 Hz frame rate.
The three grass views averaged 11.52, 13.81 and 11.29 ms. Changing
wind affected 310,064 and 285,515 centre pixels in Sward and Tufts.
No centre pixels crossed the test threshold after restoring wind.
Across the five grass transitions, mean RGB changes for 2 mm camera
steps were 0.534, 0.298, 0.140, 0.026 and 0.015 out of 255.

### Local diffuse lighting run

With the field enabled on the GTX 1650 at 1080p, the four paired views
gave the following results. Changed pixels have at least one channel
that differs by more than three levels. No restored channel differed by
more than one level. The same checks passed without mist and planar water.

| View | Mean (ms) | p95 (ms) | Changed pixels |
|---|---:|---:|---:|
| Woodland | 13.08 | 13.27 | 813,334 |
| River | 12.71 | 12.93 | 528,079 |
| Grove | 14.14 | 14.37 | 685,266 |
| Sunshower | 12.77 | 13.20 | 92,066 |

In the Woodland indirect view, removing the sun affected 1,579,476
pixels and zero with the field disabled. The clear and cloudy indirect
views differed by more than two levels at 1,514,599 pixels. At 720p,
the separate GPU gather averaged about 0.04 ms in the pass profiler.
That timing excludes the additional work in the draw shaders.

| Three 1080p repeat runs | Mean (ms) | p95 (ms) | Peak (ms) | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| River | 14.21–14.37 | 16.98–17.08 | 17.47 | 35 / 450 |
| From the clearing | 14.85–15.02 | 15.11–15.30 | 15.57 | 0 / 360 |
| Uphill through the understory | 11.49–11.71 | 12.89–13.12 | 13.39 | 0 / 360 |

These runs used `--1080p --flight --walk --understory-walk`.
The light field adds work compared with the earlier timings below.
The first river bend remains the most demanding part of the flight.
Against the same build with full reflection rows, 67 of 69 PNGs were
byte-identical. Two had a maximum channel difference of one level.

### Woodland growth before local diffuse light

Use `--understory-check` to add Thicket, Canes and Edge to the timed
views. Use `--understory-only` for those three views plus Grove and
Woodland. Each new view checks for submitted thickets, holds the clock
fixed, switches off wind, restores it and checks the centre half of the
image in both dimensions. Wind also affects older shrubs and trees.

On the GTX 1650 at 1080p with planar reflections and canopy mist,
seed 31415 used 33,571,004 bytes of vertex, index and instance buffers
for the forest and hills, up 1,413,248 bytes from the river run below.
All three new cameras recovered the original image within the four-level
per-channel tolerance after the wind reset.

| View | Submitted clumps | Mean (ms) | p95 (ms) |
|---|---:|---:|---:|
| Woodland | 53 | 12.72 | 13.05 |
| Thicket | 147 | 9.49 | 9.68 |
| Canes | 154 | 12.09 | 12.33 |
| Edge | 140 | 15.15 | 15.36 |

After all fixed views, the river flight averaged 13.75 ms, the walk
from the clearing 14.39 ms and the uphill path 11.16 ms. None of those
390 frames exceeded 16.67 ms. For shorter repeat runs, use
`--1080p --flight --walk --understory-walk` without other options.

| Three repeat runs | Mean (ms) | p95 (ms) | Peak (ms) | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| River | 13.90–14.06 | 16.15–16.66 | 16.99 | 13 / 450 |
| From the clearing | 14.40–14.55 | 14.68–14.93 | 16.01 | 0 / 360 |
| Uphill through the understory | 11.07–11.23 | 12.37–12.61 | 13.13 | 0 / 360 |

The first bend still crosses the 60 Hz frame budget on some runs.
These measurements exclude gameplay, editor overhead and presentation.

### River run before woodland growth

On a GeForce GTX 1650 with seed 31415, that earlier scene had 21,532 trees and
183 exposed river stones that generate wakes. Vertex, index and instance
buffers occupied 32,157,756 bytes. The local rock table used another
293,168 bytes. Forest statistics report these separately.

The following are synchronized frame times in milliseconds at 1080p
with planar reflections and canopy mist. For the close views, two runs
with wakes bracketed two without. Each cell reports the mean of two
32-frame averages rounded to two decimals. Only local rock wakes were
toggled. Sun focusing on the bed stayed active in all four runs.

| View | Wakes on | Wakes off | Pixels changed by more than 4 levels |
|---|---:|---:|---:|
| Eddy | 11.32 | 11.01 | 141,353 |
| Riffle | 9.87 | 9.65 | 55,696 |
| Crossing | 9.65 | 9.51 | 22,144 |

Resetting the toggle and clock left no pixel with a difference greater
than one level in any of the three views. The checks also passed at 720p
and in a separate 1080p run without planar reflections or mist.

| Moving camera | Mean (ms) | p95 (ms) | Peak (ms) | Frames over 16.67 ms |
|---|---:|---:|---:|---:|
| River after the full set of fixed views | 13.57 | 14.66 | 14.97 | 0 / 150 |
| River, three repeats | 13.81–13.85 | 16.00–16.12 | 16.90 | 1 / 450 |
| Woodland after the full set of fixed views | 13.94 | 14.24 | 14.45 | 0 / 120 |
| Woodland, three repeats | 13.94–14.10 | 14.26–14.57 | 15.04 | 0 / 360 |

The slowest repeat frame was flight frame 27. For the repeats use
`--1080p --flight --walk` without other options. On this adapter the
first bend leaves little time for additional gameplay and presentation.

### Earlier culling reference run

These are mean synchronized frame times in milliseconds for the release
example on a GeForce GTX 1650 with seed 31415 and 21,532 trees. They describe
one run with the settings above, after tightening land and shrub culling
and before joining the reed stalks to their seed heads. The separate
shoreline run below includes the joined stalks. These figures do not
predict editor frame rates.

| View | 720p without planar | 720p with planar | 1080p with planar | 1080p p95 |
|---|---:|---:|---:|---:|
| Ridge | 6.92 | 8.02 | 14.58 | 15.64 |
| River | 6.82 | 7.76 | 12.01 | 12.19 |
| Grove | 7.82 | 8.84 | 13.62 | 13.90 |
| Sun shower | 6.68 | 7.72 | 12.02 | 12.28 |
| Meadow | 7.17 | 8.12 | 12.41 | 12.68 |
| Bank | 7.06 | 8.32 | 12.88 | 13.15 |
| Woodland | 6.97 | 8.30 | 12.28 | 12.48 |

The five water checks at 1080p used the same scene and resolution.
Turning off planar reflections and canopy mist changes both the lighting
and the GPU work. These are separate runs.

| Water view | Without mirror or mist (ms) | Both enabled (ms) | Both enabled p95 (ms) |
|---|---:|---:|---:|
| Glint | 11.05 | 12.97 | 13.51 |
| Channel | 10.19 | 12.14 | 12.45 |
| Reeds | 10.34 | 12.15 | 12.66 |
| Shallows | 10.56 | 12.52 | 13.04 |
| Outflow | 11.12 | 13.23 | 13.83 |

In the glint capture at 1080p, in the 80 × 60 rectangle at (480, 950),
the shaded water averaged RGB (89, 85, 74), compared with (253, 241, 219)
before the river sampled the shadow atlas. The marker test changed
974,682 channels by more than three levels. No channel exceeded that
threshold on restoration. The separate synthetic GPU test isolates the
shadow, projected clouds and air transfer for each reflection mode.

The four 1080p panoramas used planar reflections and the distant hills.

| View | Mean (ms) | p95 (ms) |
|---|---:|---:|
| Valley | 9.69 | 9.86 |
| West | 9.45 | 9.59 |
| Bends | 11.83 | 12.12 |
| Hills in rain | 9.61 | 9.94 |

In the Valley view, switching on the horizon changed 326,114 pixels by
more than three levels in at least one channel. None were in the bottom
quarter of the frame. Switching it back restored all pixels to within
that tolerance. Culling left 78,084 of 178,826 background triangles
across seven draws. The background uses 6,336,824 bytes of
vertex and index buffers for this seed.

The separate 150-frame 1080p flight with planar reflections averaged
13.65 ms, with a 14.78 ms p95 and a 15.48 ms maximum. At the same settings
the 120-frame walk averaged 14.14 ms, with a 14.50 ms p95 and a 14.76 ms
maximum. In the 1080p sky comparison, the mean absolute difference was
0.114 per 8-bit RGB channel in the top third of that single view.
The 1080p crown test measured 1.219, 1.106, 1.074, 1.076, 0.998, 0.474,
0.377, 0.151 and 0.101 per 8-bit RGB channel at the nine probe distances
in ascending order. These are small steps across the transitions. The
full blend can still show grain as the camera moves.

Three additional flights averaged 13.67–13.91 ms, p95 15.89–16.19 ms.
The peak was 16.61 ms. Three walks averaged 14.02–14.12 ms, p95
14.32–14.42 ms and peaked at 14.74 ms. All 450 flight frames and 360
walk frames in the repeats finished within 16.67 ms. The margin is small,
especially at the first river bend. The benchmark excludes gameplay,
window presentation, SSR and contact occlusion.

| Frozen flight frame | Mean (ms) | p95 (ms) |
|---|---:|---:|
| 0 | 14.09 | 14.38 |
| 6 | 14.35 | 14.56 |
| 9 | 14.31 | 14.54 |
| 15 | 13.81 | 14.09 |
| 74 | 13.88 | 14.34 |

The 1080p aspen, silver and spreading crown close-ups averaged 14.86,
13.42 and 14.00 ms respectively. The p95 times were 15.13, 14.26 and
14.71 ms.

For the additional 1080p ground checks, grass averaged 10.50 ms, the dry
trunk 7.49 ms, the wet trunk 7.80 ms and the slope 12.15 ms. Rain changed
1,065,816 pixels by more than four levels in at least one colour channel.
Toggling SSR changed 79,510 pixels in the wet view. Restoring the dry
scene and disabling SSR returned every channel to within one level.

The seven original fixed views submitted between 341,121 and 978,706 main-pass
triangles. Geometry buffers occupied 31,337,028 bytes. The CPU retains
a 16-byte visibility bound per tree and shrub after releasing the instance
upload arrays. A separate static bound per cell lets the renderer skip
terrain and stones when only the upper canopy is visible. Shrub batches
now skip interior roots outside the wind-expanded frustum or the
distance limit as well as trimming both ends.

The Ridge camera submitted 341,121 triangles instead of 422,129 with the
same geometry before culling. Of 84 PNGs across the two resolutions and
the different reflection and mist settings, 82 were byte-identical.
With both mist and reflections off, 14 pixels in Glint and nine in
Outflow changed by one level in at least one 8-bit channel.

### Shoreline run with joined stalks, before rock wakes

This 1080p run included the joined stems, filtered seed fibres,
planar reflections and canopy mist. Geometry occupied 31,338,756 bytes.
The low views averaged 11.85 ms at Reeds, 12.27 ms at Shallows and
12.86 ms at Outflow. Their p95 times were 12.03, 12.55 and 13.12 ms.
Switching to the authored water marker changed 974,648 channels by
more than three levels in Glint. Restoring the river left none above
that threshold.

| Camera path | Mean (ms) | p95 (ms) | Peak (ms) |
|---|---:|---:|---:|
| Flight after water views | 13.16 | 14.28 | 14.65 |
| Flight repeat 1 | 13.58 | 15.96 | 16.34 |
| Flight repeat 2 | 13.62 | 15.79 | 16.59 |
| Walk after water views | 13.91 | 14.16 | 14.30 |
| Walk repeat 1 | 13.91 | 14.23 | 14.38 |
| Walk repeat 2 | 13.95 | 14.19 | 14.44 |

Use `--1080p --water-check --flight --walk` for the first run and omit
`--water-check` for the repeats. No frame exceeded 16.67 ms on either
path in these three runs. This leaves little headroom for gameplay.

## Lighting and limits

**Lighting → Local lights** shows the currently allocated slot count.
The main forward pass allocates additional 32-light pages on demand up to
the adapter's storage limit. A 2 KiB page stores 32 lights, 127 bit
masks and one list pointer. The 16 column and 8 row masks bound the
screen footprint. Each boundary plane tests a sphere for a point light
or a spherical sector for a spotlight. The 103 depth masks use eight
slices per doubling of clip W and open ends below 0.25 and above 1792.
Orthographic cameras use one depth slice and retain screen culling.

With multiple pages the renderer builds ordered lists for 13,184
screen/depth cells. In perspective views a second test rejects spheres
outside the box around each cell. A tighter sphere encloses each spot
sector. Scaling the radius for oblique projections and rounding up for
projection error keeps the test conservative. The unbounded last slice
and orthographic views use the original masks without this refinement.

The same storage binding holds the pages and an optional list table.
Its budget scales from 1 to 4 MiB at 256 words per extra emitter slot,
limited by remaining device storage. Buffer allocation rounds up to
whole power-of-two page counts within the device limit. Positions,
ranges, spot axes or the camera matrix invalidate cached lists. Colour
and power can change without rewriting unchanged indices.
`SceneRenderer::dynamic_light_cell_counts()` reports candidate and
retained references summed across the grid, before per-fragment tests.
A light can appear in many cells.

The shader traverses page masks directly for a single page, insufficient
list storage, a dense grid that exhausts the budget or more than 262,144
extra slots in the CPU refinement scratch space. Both paths retain the
same emitter order, radius, facing, cone and GGX tests. The list budget
imposes no limit on lights affecting one cell. Allocated light slots in
the editor exclude list space.
Only the first four local slots are eligible for local shadow maps and
volumetrics. Auxiliary reflection views use those four slots. Capacity is
retained for the life of the renderer to avoid reallocating as lights move.
More overlapping lights still cost more shading work.

For generated forest geometry, the primary slots and tiled lights now
share a GGX front surface response. Thin leaves and grass orient the
shading normal towards the viewer. Light arriving from the other side
gets a diffuse, pigment-filtered component with a stronger response
towards the lamp. The weight depends on the plant material, with lower
transmission along the ribs on detailed leaves. Bark, ground and stones
remain opaque. This is a local material approximation. It does not trace
a ray through successive leaves or add local shadow maps for forest
geometry. On devices without the local shadow atlas the first four
spots retain their point-light fallback.

**Canopy mist** ranges from 0 to 2 with a default of 1. In shaded 3D views
with sun cascades, the compute pass follows 176 × 100 viewing rays.
The first 40 intervals cover 96 m and use two filtered sun shadow tests
per interval. Another 11 intervals double the distance every two steps
and extend to about 4.34 km. This reaches the outer hills even from a
corner of the square. A shared boundary sample at 96 m joins both grids.
The volume occupies 6.98 MiB before driver padding while the forest is
loaded, including when the slider is at zero.

Above the near layer, extinction falls with elevation. It depends on
rainfall and on broad bands of moisture carried by the wind. Sun angle
affects scattered radiance without changing extinction. Cloud shadows
modulate sunlight within the projected cloud map. Distant air does not
test individual tree shadows. The main woodland, hills and generated
river look up the cumulative light and transmission at the actual
surface distance. Below strength 1 each receiver blends from its
zero-volume shading. At zero the volume pass is skipped. Mirrors and
the zero-volume forest use a midpoint estimate of the distant air.
Sky, authored meshes and authored water retain their own shading.

For the last 19% of the sun shadow range the forest blends into an
approximation of distant crown shadows. A 768 × 768 map records the
highest crown in each one-metre column. Six samples toward the current
sun estimate how much light reaches a distant slope. It uses 2.25 MiB.
This approximation omits terrain blocking, lower overlapping crowns and
individual branches. With hills disabled it fades over the final 16 m of
tree draw distance. With hills enabled it covers the playable forest.

The forest mixes three broadleaf shapes in seeded stands. The spreading
tree has up to 407 close and 62 middle-distance clusters. The silver birch
has 285 and 46, with a pale trunk and drooping tips. The third, an aspen
with 337 and 52, grows more frequently near the river.

Two lower branches per near template each carry four buds. Competition for
light affects whether each fork keeps leaves, remains bare or breaks off.
The same per-tree choice controls its shadow and reflection at near detail.
At middle distance these small forks drop out. Each tree also compresses
one local axis and lifts one side of the crown. The distant silhouette
projects both axes and the slope of the crown into the current view.
The column shadow map approximates the width by the mean of both axes.
Roots, collision positions and playable tree counts remain unchanged.

The spreading tree gradually exchanges its 519-triangle stem for a
4,093-triangle model across the 14–8 m approach. Its original UV islands
carry the bark along bent limbs. The close geometry occupies the front
of the same draw as the highest detail shoots, even when the upper canopy
is culled. The first detailed sun cascade makes the exchange at 9–5 m.
Reflections and regular sun cascades keep the simplified trunk. Use
`--bole-sequence` to export 240 frames around this tree from ground level
to the fork. The birch and aspen keep their own procedural stems.

The close stem adds 184,380 bytes to the shared geometry buffers.
Across 33 paired 1080p views, the main-view draw counts were unchanged.
The Bole and Fork views submitted 32,744 and 28,651 extra triangles
respectively, counting the neighbouring trees as well. The first
timed run had heavy GPU contention. A second GTX 1650 run with
`--profile`, planar reflections, bounce and no SSR or contact shadows
averaged 18.24 ms over the six paths. Of 810 frames, 600 exceeded
16.67 ms. Neither run isolates the GPU cost of the new geometry.

Close leaves inherit the sky exposure of the cluster they replace, averaged
over four corners and encoded in 64 levels alongside the shoot seed. This
is a static within-crown estimate. Wind and nearby trees still affect the
live shadow maps. In six paired 1080p views of Alder Vale the new branches
added 3,776–10,884 submitted triangles and no draw calls. The resident
geometry buffers for the entire field increased by 122,400 bytes.

Before the close stem change, restoring the wind restored every pixel
in the six tree views. Camera
steps of 2 mm at the eleven sampled tree transitions changed the centre
region by 0.065–1.395 RGB levels out of 255 on average. In the same
offscreen run on a GTX 1650 at 1920 × 1080 with planar reflections and
diffuse bounce, 405 of the 810 moving frames exceeded 16.67 ms. The
mean was 16.05 ms across the six paths. The woodland walk was slowest
at 17.43 ms on average, with a 95th percentile of 18.61 ms. These are
whole-scene timings with SSR and contact shadows disabled. They do
not isolate the cost of the new branches.

The main view
blends between levels over 36–42 m and 94–106 m with complementary
pixel masks per tree. With hills enabled and detail distance below 106 m,
the second blend ends at the selected distance and starts no earlier than
42 m. Mirrored views and the finest shadow tiles switch at
27 m and 74 m. Coarser sun tiles use the actual texel width to reduce
geometry. At 3.2 cm per texel the crown starts at medium detail. At
6.8 cm it switches to a silhouette at 54 m and at 17 cm it uses the
silhouette alone. Grass and sedges stop casting at 4.6 cm and 8 cm per
texel respectively. A separate coverage sampler uses one mip level
for shadow cutouts. In each overlap, the forest, canopy mist and river
filter the two projections independently within the safe atlas bounds,
then interpolate visibility over the last 12% of the nearer split.
The final split retains the distant crown approximation on land.
The closest two levels reject individual crowns outside the view. Distant
trees share one draw per contiguous range. Each family has three
orthographic captures of the actual near template, with a stable
mirroring choice per root. Each distant crown initially uses twelve triangles
to follow the lean, fork height and wind. Its centre rises towards the
viewer to approximate the depth of the branches. The vertex shader
passes the layer index in a flat material ID. In the main pass without
local lights or auxiliary targets the renderer collects the far runs
and draws them together after terrain and close geometry. The projection
still turns towards the eye or the sun. Branches within one capture lack
individual parallax. Fine grain can remain visible during a transition,
especially along a crown against the sky.

At template creation, each cluster corner estimates how much light
reaches it from the six signed axes. Neighbouring groups of leaves
attenuate each direction according to their area, distance and angle.
Both detail levels use the dense crown for this estimate. Three cached
sets cover the three tree families. Six four-bit
values fit exactly in a spare float of the existing vertex tint. The
vertex shader accounts for trunk twist and width when projecting the
sun into this local frame. The fragment shader separates light from
above from warm direct transmission through thin blades. Sun shadows
and cloud attenuation still control the direct contribution. The
nearest individual leaves use their blade normals and veins. Distant
trees recover the horizontal and vertical components of the surface
normal from the capture, rotate them into the observation frame and
apply the current sky, directional and local lighting. The captured
foliage brightness includes static access to the sky. The far side of
a cluster can transmit warm sunlight.

`SceneRenderer::set_forest_leaf_transmission(false)` restores the
earlier lighting response for inspection. It leaves the new edge-on
filter in place. The estimated obstruction ignores wind inside each
cluster, neighbouring trees and individual leaf thickness. Actual
shadow maps still account for moving casters within their range.
The hills now use the same material, normal, depth, indirect and
sun visibility diagnostics as the playable terrain.

Four branch captures carry the direction of individual folded leaves,
their green pigment and coverage. The main view resolves those folds
when leaves cover multiple pixels. Thin edges transmit more warm
sunlight. Two extra 512 × 512 layers cost about 2.67 MiB including
mips. Mirrors omit the tilt calculation and shadows only sample
coverage. The middle tier uses a finer pattern of smaller leaves.
Overlapping tiers select complementary ranks from a 128 × 128 periodic
blue-noise tile. Each plant has a stable offset shared by both tiers.
In the first cascade the same ranks use light-space coordinates, with
the offset packed above the material ID in the existing vertex output.
A single 32 KiB R16Uint texture serves both views. The lookup is confined
to transitions and uses no frame history. It replaces the regular diagonal
pattern and four-pixel phase blocks. It does not smooth every silhouette.
A branch viewed edge-on can still appear disconnected from the trunk.

At planting time each tree checks the 24 surrounding root candidates.
Only neighbours within eight metres reaching above 42% of its height
contribute. Their influence increases with vertical overlap and decreases
with distance. Crowded trees raise the lower forks and narrow the upper
crown. A one-sided stand lets branches reach into the opening. The stem
base and the walking collision stay fixed. This is a static estimate of
competition for light. Changing density rebuilds the stand. Branches
can still overlap and do not simulate growth over time.

The first two tree instance components hold two signed 11-bit opening
coordinates and one measure of crowding. The shader recovers yaw from
the existing seed. Near and middle branches use the same height and
spread in the camera, mirror and shadow views. The flexible outer twigs
lean farther than the leader. A folded cluster hinges through the bud
and follows the parent branch with a seeded roll. Individual secondary
stems have opposing tapers so both ends retain an edge. A distant tree
uses the same spread and leader lean with a single silhouette. The
column map shifts the approximate centre of the crown for long-range
shadows, diffuse light and rain interception. Cell culling bounds
include the actual planted crown spheres in XZ and conservative height
limits. The near shoot bands also include sideways growth.

Within 14 m,
each tree shares five root flares and three possible broken limbs with
the close shoot draw. Their 568 triangles use staggered fades and no
additional draw calls. The outer roots follow the slope sampled from
the 2 m elevation map, so individual tips can intersect finer terrain.
The closest shadow tile can include these details. They add no walking
contacts or mirror geometry. The three families keep their original planting
locations. The birch and aspen share a bark scan with distinct tints.
Two scales of three-dimensional noise distribute moss and lichen around
the trunk and across forks. The finer scale also perturbs the surface
normal. It fades as the pixel footprint grows from 8 to 25 mm.
Both scales use one repeating 32³ RGBA8 volume (128 KiB) with density
in alpha and three centred differences in RGB. The renderer creates
the volume once and shares it between trees and reflected views.

The closest layer replaces each cluster with four curved shoots, oriented
around a branch joint. A stable per-plant and per-shoot seed selects
one of three 25-leaf leaders and two lateral shoots with seven to nine
leaves each. Their masks can be mirrored around the central stem. The
same selection applies when casting detailed shadows. The four-triangle
leader and its two smaller off-axis spurs each sample a single texture
for scanned blade relief, unlit pigment and coverage. The spurs follow
the joint in the wind. Grazing angles progressively reject more of
the foreshortened cutout. The close tier also widens the tip of each
thin secondary limb on birch and aspen to meet its bud.
Every fourth joint also carries a two-segment stem with eight individually
folded leaves. Each maps one of three scanned blades onto its crease.
Local coordinates keep the midrib and light gradient aligned across
the three layouts. The main view blends this layer into the ordinary clusters
over 8–14 m for trees and 5–9 m for shrubs, measured horizontally from
the planted root. Each joint has a repeatable position in that interval,
offset by the plant seed. Its two representations overlap for 1.2 m on a
tree or 0.8 m on a shrub. The vertex shader clips the inactive geometry
before calculating wind. Ground and stone vertices skip vegetation
deformation entirely. The stems, young leaves and corresponding simple
cluster share a fade rank stored in a redundant vertex colour channel.
The simpler clusters receive diffuse sky light to keep shaded branches
from turning black during the transition. The six close shoot layers
use about 8 MiB including mip levels at 512 × 512.

Within each close tree, the index buffer starts with the lower trunk
details, followed by groups of 16 buds ordered by height. Each group
stores its full vertical range and maximum distance from the local axis.
The renderer adjusts those bounds for the individual tree's width, fork
height, lean and maximum wind. It shortens the draw at the last group
intersecting the frustum, leaving the CPU and GPU index buffers unchanged.
The full-detail counter includes the entire untrimmed shoot range.

The renderer sorts these close shoots and the near trees by root distance
across cell boundaries. Each near tree uses one of eight precomputed
triangle orders, chosen by local viewing azimuth. All orders share the
same vertices. This costs extra draws and index storage but lets visible
leaves cover more distant surfaces before shading. Where surfaces tie
in the depth buffer, changing order can change individual pixels.
The mirror uses the simpler clusters at close range. The sky contribution to
the nearest leaves approximates indirect light without tracing occlusion
between individual leaves.

The first sun cascade draws detailed shoots below 3.2 cm per shadow
texel. Trees transition from shoots to clusters over 5–9 m and bushes
over 3–5 m. The caster pass uses the light frustum, so an offscreen
branch can still block sunlight. Each joint uses the same wind, shape
and fade rank as the main camera, with complementary masks in atlas
texels during the shorter shadow transition. The single sun map and
other cascades always use the simpler cluster or silhouette. Fine
stems can fall between texels, especially in grazing light. Use
`SceneRenderer::set_forest_leaf_shadows(false)` to disable the extra
casters while keeping the receiver blend.

The ground cover slider also controls low thickets on the forest floor.
Potential roots occupy jittered 2 m squares in irregular patches under
tree crowns. Growth favours partial light. It skips refined bank terrain,
the open clearing away from trees and the base of each trunk. Lowering
ground cover removes clumps without moving the survivors. The visible
clump count measures submitted roots after frustum and distance checks.
A clump has six arching canes and 18 buds. It fades out by 44 m.
The shared stems and simplified shoots use 288 triangles. The additional
1,060 triangles of close shoots are omitted from mirrors and coarse
shadow tiles. Mature shrubs have eleven canes and 55 buds. Their spread
varies from 1.28 to 1.76 times the local template width. Each uses 814
triangles before close detail and fades out by 76 m.

Every cane has two shared rings through the bend. Side twigs start
on those same segments and persist through the 5–9 m transition.
Each bud carries four shoots at both distances. The simplified version
retains a pair of triangles per shoot, sharing its endpoints, pigment
and flip with the folded version. Each shoot estimates skylight through
the surrounding foliage in six directions at template creation. The
shorter lateral shoots inherit that shade. Thin twigs use a
smoother material than the trunks. The small folded leaves transmit
warm backlight and their veins fade with the projected pixel footprint.
The thickets have no collision. Individual branches can overlap or pass
through higher ground on steep slopes.

Each visible 2 m terrain square can carry 480 curved grass blades near
the camera. Inner blades have seven triangles and drooping outer ones
have nine. A gust travels across patch boundaries, bending tips and
reducing their vertical reach while roots remain fixed. Half of the
tufts fade out by 10.5 m and the other half by 14.5 m. The draw then
omits the faded vertices. Twenty flowering clumps reach 31 m. Four
more and eight folded strips reach 56 m. The clumps share the roots of
the close blades, with two panels joined at 44% of the height. The outer
band uses 48 triangles per 2 m square and 12 per 1 m square. Each
folded strip has three feet on the local slope. After
the seeded rotation the shader fits the bounding box of all three feet
into the patch and moves the fold as a unit. This keeps both wings at
their original width along grid lines. The tips bend in gusts and get
shorter towards both edges. Gaps between bunches keep some of the ground
visible through the bases even along the slope.

Four of the eight folds continue past 56 m on 2 m patches only. They
use 16 triangles per patch and reuse the same index and instance buffers.
The main view fades them by 76 m, up to 114 m with a narrow lens.
The distance slider can shorten this range. A separate height fade
removes them by 56 m above the roots. Neither the reflection nor the
shadow passes submit this extra band. `distant_grass_patches` reports
the subset of `grass_patches[0]` that uses this reduced geometry.

Between the folds, the ground shader intersects the view ray with
three vertical rows of short grass. It filters the same side views in
the plane of the blades, blends between X and Z rows as the view turns
and fades back to overhead textures for high angles or large pixel
footprints. These rows add shading detail without changing the depth
buffer or the skyline. The effect ends at 84 m.

The editor reports total patch submissions and the outer band separately.
One patch can cover a different area on refined banks. The count excludes
the grass material on the terrain. Of the 72 shorter textured strips,
16 taller ones reach 31 m. Four regions of the grass scan supply the
silhouettes. Shade at the centre of each square reduces grass height
beneath trees.
Folded broadleaf rosettes with eight leaves
each share the close layer and fade by 13.8 m. A full-size square has up
to four of them. They are omitted from shadow and reflection views.
One-metre squares retain one rosette and one quarter of the blades.
Each quarter-metre patch anchors two folded rush fans on the same
terrain triangle as the first detailed tuft. The two wings of a fan
share their middle edge. One fan remains to 56 m and a second crosses
it within 31 m. Four baked silhouettes, variable height, random yaw and
wind break up the placement grid. Inside 14.5 m, five longer-lived blades
and a short strip grow between the two fans. Three more blades and one
fallen leaf appear closer to the eye. These patches omit rosettes.
Fully submerged patches are skipped. The open meadow material blends
in the diffuse colour and transmitted sunlight of the short grass
between 4 and 16 m. Ground cover sets the blend strength. A repeating
3.2 m overhead view of a dense patch supplies blade tilt and pigment at
two scales. The same travelling gust drives the geometry and the material.
This layer fades between 86 and 156 m. The main view samples four height
slices of the same tile along the eye ray. The tips move farther than
the roots in a gust. Parallax fades out from 46 to 88 m and on pixels
that span too much ground. It changes shading only. Reflections use the
overhead tile alone. Sparse clumps can still show their folds on slopes.
The field also stores ground shade beneath shrub and thicket roots in
separate channels of a 1536 × 1536 RG8 texture (4.5 MiB). Each channel
fades near its own draw cutoff. This is a soft, static estimate of
occlusion, independent of the directional sun shadow.
The riverbank has its own layer of contact shade at 12 pixels per metre.
Two overlapping 576 × 1980 R8 slices follow the 48 × 328 m channel.
The generator stamps the actual root offsets and accounts for shallow
growth on both ground triangles. This field fades between 19 and 43 m.
It costs 2,280,960 bytes before padding per forest renderer, including
when the river is off. Swaying blades do not move the imprints.
A separate layer of curved sedges extends from 15 cm below water to
74 cm above it. A clump has 36 blades up close and 13 farther away.
Up to two flowering stalks carry six-sided seed heads. Each stem shares
a vertex ring with its head so wind cannot separate the two. A full
clump has 438 triangles, with six segments on each of the 23 drooping
outer leaves. The 185-triangle prefix remains unchanged in size for
distant clumps, shadows and reflections. Fibres fade to their mean colour as
the pixel footprint grows. Small stones have 23 vertices and 42 triangles
each. Stones at least 18 cm in radius use 58 vertices and 112 triangles,
with intermediate samples between the seven main lobes. Each surface
is clipped radially against five seeded planes. Three-dimensional
grain and its gradient follow the sides, with sloped layers, moss and
a dark wet band. Gravel on the bed is a shader detail with a
footprint-based fade within 24 m. The gravel and stones do not affect
the collision surface. Stones are independent of ground cover.
The generator places small fragments around larger candidates, resolves
overlap in descending radius order and assigns each stone to one cell.
Neighbouring cells retain footprints for plant exclusion and ground
shading. The same clump can span a cell seam without doubling its wake.
Sedge roots and quarter-metre patch centres respect stone footprints.
Small fragments also mark the existing bank shade map at 12 pixels per
metre, filling the gaps between terrain vertices.
Individual bent blades can still intersect a rock. Grass roots
follow the same two planes as the walking controller. The bank uses height
above water to vary blade growth. Flowering grass tufts fade by 17 m.
Grass shadows and grass reflections stop at 31 m. The main view
includes camera height in the grass distance test.

Ferns grow in colonies on shaded ground away from trunk bases and
refined riverbanks. Understory controls their density and size. The
root position follows the walking surface. Each plant has ten fronds
with independent angles, age, droop, wind response and shading. Folded
surfaces flatten between 4.5 and 7.96 m from the eye. At 8 m the
renderer switches from 1,280 to 80 triangles per plant. Shadows and
reflections use the lighter mesh throughout. Cascades with a texel
pitch of 4.6 cm or more omit ferns. Growth and the soft soil imprint
fade by 44 m horizontally. The editor reports submitted plants and the
subset using folded leaves. The individual leaflets still use cutouts.
This layer has no collision and its fronds can cross other vegetation.

Bramble patches follow the same undergrowth control. The generator
favours partial shade, avoids trunk bases, steep slopes and the refined
riverbank, and samples the ground gradient once per root. Each clump
has six arching canes with 54 leaflets. Height and spread vary by cane.
Upright canes carry higher leaves while older stems spread along the
ground. Four scanned blades include one with yellow, dry edges. The
renderer samples a matching normal map for nearby leaves. The local
canopy estimate and height of each blade modulate its sky fill.
The five petals and fourteen stamens of each blossom close towards the
same node as its stem. Gusts flex individual leaves around their fixed
petioles. From 4.5 to 7.96 m the bends flatten to match the low-detail
mesh. At 8 m the main view switches from 1,638 to 180 triangles per clump. Shadows and reflections
use the simpler shape. As with ferns, the plants fade by 44 m, use
cutouts and do not have collision. The editor shows submitted and
close-up counts separately.

In rain, upward-facing bramble blades can carry beads up to four metres
from the eye. A spherical cap changes the local normal, reflects the sky
and sunlight, and offsets a second sample of the leaf pigment. The
projected texel footprint fades subpixel beads. They follow the surface
as the cane and blade move. The model approximates water retained by a
leaf. It does not simulate individual impacts, coalescence or runoff.

Up to 96 curled fallen leaves per 2 m square use the crown map to
concentrate litter under trees. Their vertices follow local terrain
gradients. The leaves shrink between 5.2 and 8 m. A 1 m square uses a
quarter of the leaf and tuft counts. The close grass, rosettes and litter
share the patch draw, and the mirrors and sun shadow cameras omit them.
At grazing angles the cutout tufts can still look flat.

Ground within 33 m and bark within 24 m sample normal and roughness
maps. Three surface layers store occlusion and the fourth packs the
brightness of the birch scan. Together they occupy about 21.33 MiB
including mip levels, plus about 1.33 MiB for the extra colour cutout.
Rain and proximity to the water line increase the reflection of skylight.
When enabled, screen-space reflections can replace that contribution on
wet surfaces. The material response follows rain intensity immediately.
There is no simulation of water pooling or drying time.

Wind and airborne rain use the pose clock. Two volumes move through
the world with up to 80,000 candidate streaks at full rain. They fade
at their boundaries and wrap around the eye. A 12–21 ms exposure projects
each trajectory in pixels. The drop shader samples the crown map eight
metres above each drop along its trajectory to estimate shelter. Clouds
and cascaded shadows modulate direct glints. Wind moves varying concentrations
of rain through the mist volume. This approximation excludes roof collision
and interception by individual leaves. Streaks use the current camera
pose for the whole exposure.

The shader estimates water height from three displaced grid vertices
when a streak approaches the surface. The resting cell selects the triangle,
so height can differ near its moving edges. Near the generated channel
the final stretch of each impact trajectory and up to four ejected beads
follow the water clock. They use the actual ring sites, with new positions
each cycle. These trajectories are separate from the bulk airborne drops.
Spray fades by 10 m and stays in the central channel. It is omitted over
authored water. `SceneRenderer::set_rain_particles(false)` disables both
particle draws. `set_river_spray(false)` disables only the impact draw.
The automatic river uses the same bend
parameters as the terrain to orient moving ripples. This is a surface
shading effect and does not change physics or the authored water spectrum.
Nearby bark and ground receive four filtered shadow samples per cascade.
Thin foliage and more distant surfaces use one per cascade. The automatic
river uses changing ripple directions and blends warm mist into rainy,
sunward reflections.

The default spatial filter uses its existing nine samples to reduce
subpixel contrast in shaded forest scenes. This filter applies across
the image, including other visible geometry. Disabling spatial AA or
selecting Fast Approximate AA bypasses it.
