# SolidWorks

[Handoffs](README.md) · [Part](../../codec/native/solidworks-part.md) · [Assembly](../../codec/native/solidworks-assembly.md) · [Drawing](../../codec/native/solidworks-drawing.md) · [Materials](../../codec/native/solidworks-material.md)

Match document roles with versioned evidence. Qualify SLDPRT, SLDASM, SLDDRW, SLDBLK, SLDDRT, SLDMAT, PRTDOT, ASMDOT and DRWDOT separately. A compound-file header cannot certify any one document role.

For compound containers validate sector ownership, chains, sizes and directory bounds. Preserve allocation tables, slack bytes, small streams and unknown sectors. Compare compressed storage for a one-feature edit, a configuration change and a full resave. Reject cycles and overlap.

For viewing, test two occurrences of a component, configuration switches, per-face display overrides and missing or suppressed parts. Keep drawing sheets separate. Verify a physical material property and its units independently of the displayed appearance.
