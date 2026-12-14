"""An example worker that writes a Markdown summary from a mesh artifact."""

from talos_ci.workers import WorkerContext, WorkerResult, WorkerSpec

SPEC = WorkerSpec("mesh_notes:run", "example-mesh-notes:v1")


def run(context: WorkerContext) -> WorkerResult:
    mesh = context.inputs["mesh"]
    output = context.outputs["notes"]
    output.parent.mkdir(parents=True, exist_ok=True)
    size = mesh.stat().st_size
    output.write_text(f"# Mesh notes\n\nSource: {mesh.name}\n\nBytes: {size}\n", encoding="utf-8")
    return WorkerResult(
        metrics={"mesh_bytes": size},
        solver_name="Mesh Notes",
        solver_version="1",
        solver_digest=SPEC.digest,
    )
