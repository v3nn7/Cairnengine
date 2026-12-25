# Embedded skeletal glTF scene placement (Cairn 0.1.3)

The GLB importer deliberately builds static geometry for material and primitive
validation. The native renderer has a separate GPU skin path for neutral rigged
characters/objects. Scene placement now selects it when CPU compatibility checks
succeed. The original source asset is not rewritten.

## Supported scope

- Self-contained GLB 2.0 with one skinned mesh node, one dense triangle
  JOINTS_0/WEIGHTS_0 attribute set and at most 256 joints.
- First embedded animation (animations[0]), STEP or LINEAR animation TRS
  channels accepted by the existing rig decoder. Existing native renderer clock
  loops this clip. The editor reports duration and clip count; other clips are not
  selected or imported into a new controller.
- Static material/primitive checks still run first. Joint indices, finite values,
  weight/geometry layout and the bind pose are validated on CPU. GPU storage and
  dispatch limits are checked at actual upload. GPU load failure retains the
  existing static fallback and renderer diagnostic.

The serialized scene uses the existing fields, not a new schema. A supported
inserted entity stores mesh_path as the project-relative original GLB and
tag: "Skinned". Save normally to persist the tag. Existing scene tags and static
insertion paths remain unchanged.

Unsupported unskinned transform animation, morph animation, multiple skinned
mesh nodes, external glTF skin buffers, sparse/CUBICSPLINE skeletal animation,
and incompatible inputs remain static; placement explicitly logs the cause.
Additional animation graphs and general scene-node clip import are separate work.
This is not a full animation clip browser, blend graph, or root-motion system.

This compatibility check is not a GPU execution certificate. Run the existing
Cairn GPU skin tests and a neutral rigged asset in the editor/player on the
target device before promoting a release.
