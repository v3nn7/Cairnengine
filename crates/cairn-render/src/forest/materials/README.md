# Woodland materials

## Wind

Trees bend after "Vegetation Procedural Animation and Shading in Crysis" by Tiago Sousa
([GPU Gems 3, chapter 16](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-16-vegetation-procedural-animation-and-shading-crysis)):
smoothed triangle waves, a stiff foot and a constant stem length. The slower swing of heavy trees
follows the trunk motion of [tuxalin/vegetation-shader](https://github.com/tuxalin/vegetation-shader) (MIT).

## Textures and models

The following maps and cutouts use assets distributed by [Poly Haven under CC0](https://polyhaven.com/license).

| Asset | Maps |
|---|---|
| [Bark Brown 02](https://polyhaven.com/a/bark_brown_02) | Diffuse, OpenGL normal and ARM |
| [Forest Floor](https://polyhaven.com/a/forest_floor) | Diffuse, OpenGL normal and ARM |
| [Leafy Grass](https://polyhaven.com/a/leafy_grass) | Diffuse, OpenGL normal and ARM |
| [Fern 02](https://polyhaven.com/a/fern_02) | Diffuse and alpha |
| [Shrub 01](https://polyhaven.com/a/shrub_01) | Diffuse, alpha and OpenGL normal, rendered wildflower cutout |
| [Grass Medium 01](https://polyhaven.com/a/grass_medium_01) | Meadow grass and seed head cutout, diffuse and alpha for short tufts |
| [Grass Ground](https://polyhaven.com/a/grass_ground) | Grass and shoreline diffuse |
| [Tree Small 02](https://polyhaven.com/a/tree_small_02) | Three distant views, two leaf clusters, simplified trunk and foliage positions |

The silver birch and aspen also use [Birch Bark 01 from cgbookcase](https://www.cgbookcase.com/textures/birch-bark-01)
under [CC0](https://www.cgbookcase.com/textures). The three 512 × 1024
PNG files contain base colour, DirectX normals and roughness. At upload
the renderer repeats the scan twice across a square, flips the normal
map's green channel for OpenGL and packs the normal XY, brightness and
roughness into the fourth surface layer. The shader changes the tint,
scale and mix of dark bark at ground level for each tree family.

The renderer loads the maps when creating the forest atlas. The individual
folded leaves and fallen leaves use the shrub silhouettes. Layer 3 packs
two blades from Fern 02 at the source texel density. The long blade
uses two adjacent 440-pixel strips with overlapping margins at the
join. The shorter blade occupies the third strip. Both levels of detail
duplicate the middle row of vertices so no triangle crosses UV windows.
The additional PNGs are orthographic Cycles
renders of the CC0 glTF geometry with diffuse, translucent and alpha-masked
materials. The two `leaves_*.png` renders isolate leaf clusters from upper branches.
The live meshes supply the wood so branches follow their parent joints.

The bramble uses four individual blades from the same Shrub 01 scan.
`atlas::bramble_cards` aligns the midribs and clips each row to the
connected opaque interval around the vein. The four masks and diffuse
colours share two 512 × 512 layers, each with a 240 × 400 texel region
per blade. The normal X and Y components for the first pair occupy RG
in a third layer. The other pair occupies BA. RGB is encoded to sRGB
before upload while alpha stays linear. Only the two colour layers use
premultiplied filtering. The three layers add about 4 MiB including mips.

`bake_sprays.py --shoots` renders three leaders with 25 folded leaves
each (`shoot_0.png` through `shoot_2.png`) and three lateral shoots with
8, 9 and 7 leaves (`shoot_3.png` through `shoot_5.png`). The renderer
attaches two independently selected lateral shoots at 37.5% of each
leader's length. Each stem starts at the bottom centre, 1.3% up the card.
The slender stalk under each scanned blade is reinforced with a tapered
petiole at bake time to keep the attachment visible at lower resolution.

Cycles emission outputs an unlit data map. R and B represent camera-space
normal X and Y, scaled by 0.48 and offset by 0.5. The Shrub 01 OpenGL
normal map adds the blade relief before encoding. G stores 0.012 for
wood or 0.064 plus 0.86 times the scanned linear green for foliage.
A stores coverage. Blender's Standard view transform encodes RGB in
sRGB. The atlas premultiplies RGB by coverage in linear space before
filtering. The shader reverses this after the cutout test. The older
`spray_*.png` colour and normal pairs are no longer loaded.

The `--boughs` option builds four branch meshes for the near and middle
tiers with the same leaf scan and normal encoding. The two near meshes
have twelve stems, each with five spurs of seven folded leaves and one
terminal leaf per stem (432 leaves). The two larger branches have
nineteen stems with nine spurs each and smaller blades (1,216 leaves).
They are only needed at bake time. The runtime atlas packs the two
components of the normal in R and B, the green channel of the diffuse
capture in G and its coverage in A. The renderer reconstructs hue from
leaf position, tree seed and light. The older `leaves_*.png` renders
remain inputs for the Blender previews of the slender trees.

The nine `stand_*.png` maps are orthographic renders of the common
tree skeletons and foliage. The two optional lower forks per tree are
absent at this distance. Their positive wood tags and negative foliage
tags have magnitude 3–4 or 5–6. The offline rasterizer skips both when
computing extents and visibility. Each family has three views spaced 120°
apart. The offline rasterizer in `geometry/impostor.rs` tests 4 × 4
subsamples per texel against the trunk, branches and masked leaf
clusters. It retains the closest surface per subsample. The front
depth of each texel is compared to its neighbours at four distances
in eight directions. Occluded foliage gets less diffuse light and
its shading normal bends towards open space. This uses the existing
atlas channels and does not bake in a particular sun direction.
Red and blue store horizontal and vertical normal components in the
projection frame. Green stores leaf brightness weighted by sky access, with zero
reserved for wood. Alpha is coverage. The atlas reduces those channels
in linear space, weighting RGB by coverage. Layers 12, 13, 15, 16 and
36 through 40 use these maps. The hills also sample the same nine
views. The older `crown_*.png` previews are no longer in the atlas.

Layers 1, 8 and 9 use three periodic maps generated from an original
48 × 48 stand of lobed crowns in `horizon/crowns.rs`. The top surface
(`hills_canopy.png`) stores normal X, pigment with diffuse occlusion,
normal Z and relative height. `hills_axes.png` stores the sine of the
obstruction angle in +X, +Z, −X and −Z order. `hills_diagonals.png`
uses (+X,+Z), (−X,+Z), (−X,−Z), (+X,−Z). RGB uses sRGB encoding and
alpha is linear. All four channels filter independently. To regenerate
in a fresh folder from the repository root, run the following in PowerShell.

```powershell
$env:CAIRN_BAKE_RIDGES = Join-Path (Get-Location) 'target/new-hill-maps'
cargo test --release -p cairn-render --lib forest::horizon::crowns::bake_hills -- --ignored --nocapture
Remove-Item Env:CAIRN_BAKE_RIDGES
```

To regenerate the nine views, use an absolute path to a fresh directory
whose parent exists. Run from the repository root in PowerShell.

```powershell
$env:CAIRN_BAKE_TREES = Join-Path (Get-Location) 'target/new-tree-views'
cargo test --release -p cairn-render --lib forest::geometry::impostor::bake_tree_views -- --ignored --nocapture
Remove-Item Env:CAIRN_BAKE_TREES
```

Check the output before replacing the nine files in this directory.
If a template changes shape, update the matching `STAND_FRAME` entry in
`stand.wgsl` from the printed bounds. The normal test suite checks those
frames, the transparent gutters and the directional range of each map.

The two `swath_*.png` captures each contain two side views of original
grass stands. Each stand uses two staggered rows of thirteen bunches,
each with sixteen folded blades and occasional flowering stems. The
red and blue channels store the normal's X and Y components scaled by
0.46 and offset by 0.5. Green stores pigment and self-occlusion. RGB
is premultiplied in linear space at upload, before mip generation.
The older `tussocks_0.png` and `tussocks_1.png` are not loaded. Each of the two `panicles_*.png` captures
contains two clumps of eighteen blades. Flowering stalks vary between
compact seed heads and an open spray with thin awns. One clump has
no flowers. The separate `tussocks_top.png` overhead
capture repeats across tile boundaries. Its 3.2 m square contains 1,024
bunches of fourteen blades with copies where they overlap an edge. Red
and blue store the X and Z components of the blade normal scaled by 0.48
and offset by 0.5. Green stores pigment and local shade. Four additional
`meadow_layer_*.png` captures clip the same tile at 4.5, 11, 17.5, 24
and 50 cm above the roots. Alpha stores blade coverage within each cut.
The shader adds sun, wind and sky lighting at runtime. These nine layers
use about 12 MiB including mip levels.

`bank_rushes.png` contains four original 44 cm square orthographic
captures. The clumps use three to five shoots, each with thirteen twisted
blades, plus a seed head on the first. The generator keeps a transparent
border around every quadrant. The two folded fans at a planted root
select different variants of this layer at runtime. It adds 1,398,080
bytes including eight RGBA8 levels.

The three surface layers each store two normal components, ambient occlusion
and roughness as four linear channels at 1024 × 1024. The upload path reads
the red and green channels of each OpenGL normal map and the red and green
channels of its ARM map. All four values are averaged independently for the
smaller mip levels. The colour atlas retains its own alpha-weighted filter.

The binary assets use little-endian 16-bit integers and a Y-up coordinate
system. The renderer normalizes the source height to one unit before
instancing. The bole and bud files come from Tree Small 02 LOD0.

* `bole.bin` and `bole_mid.bin` contain triangle lists from the welded,
  decimated trunk. Each vertex stores XYZ in units of 0.1, 0.2 and 0.1 mm,
  respectively, then a normal scaled by 30000.
* `bole_close.bin` retains the UV islands and joins of the original
  Tree Small 02 trunk. Run [bake_bole.py](../../../../../examples/alder-vale/bake_bole.py)
  with Blender 5.2, the CC0 glTF file and its adjacent `tree_small_02.bin`.
  The script reads just the wood primitive and samples 64 rays per welded
  vertex against the original wood out to 16 cm. The file starts with a
  u16 vertex count. Each 17-byte record stores the same six i16 values
  as `bole.bin`, followed by UV as two UNORM16s and local visibility as
  UNORM8. A list of u16 triangle indices follows. UV seam vertices share
  the same position, normal and visibility.
* `buds.bin` and `buds_mid.bin` store the centroids of sampled leaf faces
  grouped into 0.315 m and 0.74 m cells. Each record stores XYZ in units
  of 0.2 mm and a relative cluster size scaled by 10000.

* `silver_tree.bin` contains 307 joints from an independent procedural
  skeleton. Each 12-byte record stores signed XYZ scaled by 30000, then
  unsigned radius scaled by 1000000, parent index and leaf-cluster width
  scaled by 30000. The first 13 joints form the trunk. Each of the 21 limbs
  has two major joints, then four stems with two tips each. The two
  `silver_*.png` views use the same skeleton, bark map and leaf renders.
* `aspen_tree.bin` uses the same joint layout with 363 joints. The 25
  lower-set, rising limbs give this tree a narrower crown. Two orthographic
  captures of that skeleton provide `aspen_0.png` and `aspen_1.png`.

The camera and the first sun cascade use `coverage.bin`, an original
128 × 128 periodic void-and-cluster ordering of all 16,384 texels.
Each texel stores a little-endian 16-bit rank. The shader samples
texel centres of the rank distribution without interpolation.
To reproduce it in a fresh file with no external assets, run from
the repository root. The generator refuses to overwrite an existing
output file.

```sh
rustc --edition 2024 -O examples/alder-vale/bake_coverage.rs -o target/bake_coverage
target/bake_coverage target/coverage.bin
```

The original glTF and Blender are unnecessary at runtime. To regenerate the
two slender trees and the close shoots in separate directories, run from the project root using Blender 5.2.

```sh
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_silver.py -- crates/cairn-render/src/forest/materials target/silver-tree
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_silver.py -- crates/cairn-render/src/forest/materials target/aspen-tree --aspen
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_sprays.py -- crates/cairn-render/src/forest/materials target/shoots --shoots
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_sprays.py -- crates/cairn-render/src/forest/materials target/boughs --boughs
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_meadow.py -- target/grass-strips
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_meadow.py -- target/grass-swath --swath
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_meadow.py -- target/grass-seeds --panicles
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_meadow.py -- target/grass-bank --rushes
blender --background --factory-startup --disable-autoexec --python-exit-code 1 --python examples/alder-vale/bake_meadow.py -- target/grass-layers --strata
```
