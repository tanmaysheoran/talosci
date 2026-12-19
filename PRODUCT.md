# Product

## Platform
Web. A standalone, locally opened HTML technical note at `docs/how-talosci-works.html`.

## Users and purpose
A reader who codes, has an aerospace background, and wants a detailed refresher on how TalosCI stores meshes and runs a CI pipeline. Follow one Formula Student rear-wing edit (flap 18° → 22°) through content-defined mesh storage and then through the versioned solver DAG, gates and provenance record.

## Evidence
Use the repository's `fsae-rear-wing` example, measured CLI runs, and implementation source. Keep the STL codec and the opt-in OpenFOAM polyMesh delta separate. State the small-mesh cell-reuse result honestly (0/2 on 7,864 triangles) and cite the spec's 300k-triangle benchmark for larger-scale reuse. Preserve the TalosCI research-site visual identity.
