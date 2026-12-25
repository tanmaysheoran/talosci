# Simulation result visualization

[Rendering](README.md) · [Ansys](../formats/ansys.md)

Match field records to an immutable mesh and zone map. Require compatible topology, source IDs, point/cell/face association and tuple counts. Track frame, time, units, components, validity and the source of min/max values. Reject a same-sized unrelated mesh. Never convert missing results to physical zero.

Expose quantity, component, step and time selectors, a labeled legend, selection readout and an explicit deformation multiplier when data supports it. Maintain original geometry and bounds separately. Preserve discontinuities at interfaces and missing samples. Distinguish a supplied slice from an interactive cutting plane.

Validate pressure and velocity on a CFD case and displacement and stress on a structural example. Include negative values, constant fields, NaNs, absent units, mismatched connectivity and a stale timestep response. A missing or rejected result must leave geometry usable.
