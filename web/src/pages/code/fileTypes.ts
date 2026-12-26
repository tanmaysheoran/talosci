import type { IconName } from "../../components/ui/Icon";
import { extensionOf, SYMLINK_MODE, type ListingItem } from "../../core/tree";

interface FileType {
  label: string;
  icon: IconName;
}

const MODELS: Record<string, string> = {
  ".stl": "STL mesh",
  ".obj": "OBJ mesh",
  ".ply": "PLY mesh",
  ".ugrid": "UGRID mesh",
  ".step": "STEP model",
  ".stp": "STEP model",
  ".p21": "STEP model",
  ".iges": "IGES model",
  ".igs": "IGES model",
  ".glb": "glTF scene",
  ".gltf": "glTF scene",
  ".fbx": "FBX scene",
  ".blend": "Blender scene",
  ".ma": "Maya scene",
  ".mb": "Maya scene",
  ".f3d": "Fusion design",
  ".f3z": "Fusion archive",
  ".fcstd": "FreeCAD document",
  ".sldprt": "SOLIDWORKS part",
  ".sldasm": "SOLIDWORKS assembly",
  ".slddrw": "SOLIDWORKS drawing",
  ".sldblk": "SOLIDWORKS block",
  ".wbpj": "Ansys project",
  ".wbpz": "Ansys archive",
  ".cdb": "Ansys mesh",
  ".cas": "Fluent case",
  ".cas.h5": "Fluent case",
  ".cas.gz": "Fluent case",
  ".msh": "Volume mesh",
  ".msh.h5": "Fluent mesh",
  ".msh.gz": "Fluent mesh",
  ".dat.h5": "Fluent results",
  ".dat.gz": "Fluent results",
  ".cgns": "CGNS dataset",
  ".sim": "STAR-CCM+ simulation",
  ".ccm": "STAR-CCM+ mesh",
};

const DOCUMENTS: Record<string, string> = {
  ".yaml": "YAML",
  ".yml": "YAML",
  ".json": "JSON",
  ".toml": "TOML",
  ".md": "Markdown",
  ".markdown": "Markdown",
  ".txt": "Text",
  ".log": "Log",
  ".py": "Python",
  ".csv": "CSV table",
  ".parquet": "Parquet table",
  ".png": "PNG image",
  ".jpg": "JPEG image",
  ".jpeg": "JPEG image",
  ".gif": "GIF image",
  ".webp": "WebP image",
  ".avif": "AVIF image",
  ".svg": "SVG image",
};

export function fileType(path: string): FileType {
  const extension = extensionOf(path).replace(/^\.blend\d+$/, ".blend");
  if (Object.hasOwn(MODELS, extension)) return { label: MODELS[extension], icon: "cube" };
  if (Object.hasOwn(DOCUMENTS, extension)) return { label: DOCUMENTS[extension], icon: "file" };
  return { label: extension.slice(1).toUpperCase() || "File", icon: "file" };
}

export function itemType(item: ListingItem): FileType {
  if (item.kind === "folder") return { label: "Folder", icon: "folder" };
  if (item.entry.mode === SYMLINK_MODE) return { label: "Symbolic link", icon: "link" };
  return fileType(item.path);
}

const UNITS = ["KB", "MB", "GB", "TB"];

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1023.95 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(1)} ${UNITS[unit]}`;
}

export function sizeLabel(size: number | null | undefined): string {
  if (size === undefined) return "";
  return size === null ? "—" : formatBytes(size);
}
