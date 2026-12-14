# Mesh notes plug-in

Install the Python package in the Talos environment with `uv pip install -e examples/workbench-plugin`.
The worker declares its pinned cache digest in `mesh_notes:SPEC`; Talos imports the worker callable
only when the stage has no cached derivation.

Add this stage to the wing example's `talos.yaml`:

```yaml
mesh_notes:
  worker: example.mesh_notes
  inputs:
    mesh: geometry.mesh
  outputs:
    notes: build/rear-wing.mesh-notes.md
```

To compile the viewer into the workbench, copy `MeshNotesViewer.tsx` into `web/src/plugins/`,
import `registerMeshNotes` from `./MeshNotesViewer` in `web/src/plugins/index.ts`, and call
`registerMeshNotes(registry)` before rebuilding `web/`. Open the generated Markdown file and
select **Mesh Notes** from its viewer picker.
