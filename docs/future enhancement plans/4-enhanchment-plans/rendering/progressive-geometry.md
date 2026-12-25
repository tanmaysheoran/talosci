# Progressive geometry

[Rendering](README.md) · [Scene](engineering-scene.md)

Start with targets of 50,000, 250,000 and 1,000,000 triangles. Allow original detail within resource limits. These are display budgets. A smaller complete model can stop immediately. A constrained mesh can need a different safe budget. Report what was displayed and why refinement stopped.

Request successive levels using the same snapshot, path, part and tessellation quality. Preserve camera and selection; replace complete buffers together. Invalidate both sides of a stale comparison. Release resources when changing revision or closing the view. Keep an existing valid level after a failed upgrade.

Use a versioned binary contract for large arrays. Validate lengths, alignment, finite coordinates, index bounds and color cardinality before upload. Reject extra data. Keep old JSON and fixed static bundles usable. Test out-of-order responses, bad metadata, oversized models, denied reads, missing originals and canceling during refinement.
