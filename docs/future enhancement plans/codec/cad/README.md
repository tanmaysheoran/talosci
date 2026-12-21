# CAD exchange, meshes, scenes and scans

[Shared implementation](../README.md) · [Name lookup](../extensions.md) · [Acceptance suite](../verification.md)

## Shared work

1. Start with `cad/step` and `cad/stl` to capture today's paths. `python/talos_ci/cad_tools.py` owns `ensure_step_cache`, `tessellate_step_bytes` and `stl_file_to_preview_dict`. `python/talos_ci/server/repos.py::api_mesh_preview` already handles STEP/IGES and delegates other meshes. `web/src/viewers/files/modelGeometry.ts` supplies local geometry handling. Keep these paths operational while moving discovery into the shared API.
2. Provide source-space geometry, length unit, axis, handedness, world transform and display scale separately. Convert to mm for the existing CAD pipeline only with known units; keep unknown coordinates native. Preserve full precision until origin shifting. Report bounds before decimation. Never derive watertight volume from open or sampled surfaces.
3. Split instance identity from definition identity. Compose transforms once, detect mirrored winding and keep source entity IDs through triangulation. For scenes and clouds use deterministic sampling by source index or spatial bucket; include selection and quality in cache keys. Validate normals, accessor counts and winding on an independently exported asymmetric fixture.
4. Share the Part 21 scanner with IFC and [STEP-NC](../manufacturing/step-nc.md). Share glTF accessors between GLB and JSON, USD layer composition across encodings and LAS coordinate scaling with LAZ. For printable packages see [3MF](../manufacturing/3mf.md) and [AMF](../manufacturing/amf.md). Keep all linked material, texture and model reads within the resolved snapshot.

Compare geometry and missing-dependency states in `tests/integration/test_step_cad.py`, `crates/talos-core/tests/mesh_golden.rs` and `web/src/viewers/files/modelGeometry.test.ts`. Use a translated 20 × 10 × 2 mm plate to detect transposed axes and duplicate unit conversion. Add one unscaled STL and a second instance with negative scale.

**References:** [NIST STEP](https://www.nist.gov/services-resources/software/step-file-analyzer-and-viewer), [STEP compression guidance](https://www.mbx-if.org/home/wp-content/uploads/2024/05/rec_prac_file_compression_v13.pdf), [glTF 2](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html), [OpenUSD](https://openusd.org/release/), [buildingSMART IFC](https://ifc43-docs.standards.buildingsmart.org/), [LAS specifications](https://lasformat.org/).

## Format plans

| Format | Names and candidates | Reader approach |
|---|---|---|
| [STEP Part 21](step.md) | `.step`, `.stp`, `.p21` | Scene graph and geometry |
| [Compressed STEP](step-zip.md) | `.stpz` | Package directory and members |
| [IGES](iges.md) | `.igs`, `.iges` | Scene graph and geometry |
| [STL surface](stl.md) | `.stl` | Geometry and topology |
| [Wavefront OBJ](obj.md) | `.obj` | Geometry and topology |
| [Wavefront material library](mtl.md) | `.mtl` | Static document records |
| [Polygon File Format](ply.md) | `.ply` | Geometry and topology |
| [glTF JSON scene](gltf.md) | `.gltf` | Scene graph and geometry |
| [Binary glTF](glb.md) | `.glb` | Scene graph and geometry |
| [Autodesk FBX](fbx.md) | `.fbx` | Scene graph and geometry |
| [Parasolid text transmit](parasolid-text.md) | `.x_t` | Local document provider |
| [Parasolid binary transmit](parasolid-binary.md) | `.x_b` | Local document provider |
| [ACIS SAT](acis-text.md) | `.sat` | Local document provider |
| [ACIS SAB](acis-binary.md) | `.sab` | Local document provider |
| [JT product visualization](jt.md) | `.jt` | Local document provider |
| [Dassault 3D XML](3dxml.md) | `.3dxml` | Package directory and members |
| [AutoCAD DXF](dxf.md) | `.dxf` | Vector sheets and layers |
| [AutoCAD DWG](dwg.md) | `.dwg` | Local document provider |
| [Drawing template](dwt.md) | `.dwt` | Local document provider |
| [Drawing standards](dws.md) | `.dws` | Local document provider |
| [COLLADA](collada.md) | `.dae` | Scene graph and geometry |
| [USD text layer](usda.md) | `.usda`, `.usd` | Scene graph and geometry |
| [USD crate](usdc.md) | `.usdc`, `.usd` | Scene graph and geometry |
| [USD package](usdz.md) | `.usdz` | Package directory and members |
| [X3D XML](x3d.md) | `.x3d` | Scene graph and geometry |
| [X3D Classic encoding](x3dv.md) | `.x3dv` | Scene graph and geometry |
| [X3D binary encoding](x3db.md) | `.x3db` | Scene graph and geometry |
| [VRML world](vrml.md) | `.wrl` | Scene graph and geometry |
| [3D Studio interchange](3ds.md) | `.3ds` | Scene graph and geometry |
| [Industry Foundation Classes](ifc.md) | `.ifc`, `.p21` | Scene graph and geometry |
| [Packaged IFC](ifczip.md) | `.ifczip` | Package directory and members |
| [LAS point cloud](las.md) | `.las` | Spatial samples |
| [LAZ compressed points](laz.md) | `.laz`, `.las` | Spatial samples |
| [E57 scan exchange](e57.md) | `.e57` | Spatial samples |
