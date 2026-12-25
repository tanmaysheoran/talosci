# Ansys

[Handoffs](README.md) · [Application index](../../codec/ansys/README.md) · [Fields](../rendering/simulation-fields.md)

Start with [Fluent mesh](../../codec/ansys/fluent-mesh-hdf5.md), [case](../../codec/ansys/fluent-case-hdf5.md) and [data](../../codec/ansys/fluent-data-hdf5.md). Validate the HDF5 structure, role, supported dimensionality, zones and identifiers independently. Keep legacy and compressed variants separate. A DAT or MSH suffix cannot establish a solver or matching case. Test a different mesh with the same counts.

For [Workbench](../../codec/ansys/workbench-project.md), resolve design points and references in the immutable project tree. For [Mechanical](../../codec/ansys/mechanical-database.md), [CDB](../../codec/ansys/mapdl-cdb-archive.md) and [structural results](../../codec/ansys/mapdl-structural-results.md), retain body, material, node, element and result location identifiers. Distinguish assigned material from stress contours. Verify displacement at a known node and time step. Suppress unsupported joins.

Price addressable HDF5 extents including indexes, padding and filtered chunk payloads. Preserve the original compressed bytes. Never follow external links, invoke untrusted filters or open sibling files during checkout. Qualify the other application roles through the family index.
