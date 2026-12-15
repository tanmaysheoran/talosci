export interface TreeEntry {
  path: string;
  artifact_id: string;
}

export interface DirectoryNode {
  name: string;
  path: string;
  directories: Map<string, DirectoryNode>;
  files: { name: string; path: string; artifact_id: string }[];
}

export interface DirectoryListing {
  path: string;
  directories: { name: string; path: string; isOpenFoamCase: boolean }[];
  files: { name: string; path: string; artifact_id: string }[];
  readmePath: string | null;
  isOpenFoamCase: boolean;
}

function makeDir(name: string, path: string): DirectoryNode {
  return { name, path, directories: new Map(), files: [] };
}

export function treeOf(entries: readonly TreeEntry[]): DirectoryNode {
  const root = makeDir("", "");
  for (const entry of entries) {
    const parts = entry.path.split("/").filter(Boolean);
    if (parts.length === 0) continue;
    const name = parts.pop()!;
    let current = root;
    const prefix: string[] = [];
    for (const part of parts) {
      prefix.push(part);
      let child = current.directories.get(part);
      if (!child) {
        child = makeDir(part, prefix.join("/"));
        current.directories.set(part, child);
      }
      current = child;
    }
    current.files.push({ name, path: entry.path, artifact_id: entry.artifact_id });
  }
  return root;
}

export function detectOpenFoamCases(entries: readonly { path: string }[]): Set<string> {
  const cases = new Set<string>();
  for (const { path } of entries) {
    if (path === "system/controlDict") {
      cases.add("");
    } else if (path.endsWith("/system/controlDict")) {
      cases.add(path.slice(0, -"/system/controlDict".length));
    }
  }
  return cases;
}

export function listDirectory(entries: readonly TreeEntry[], rawDirPath = ""): DirectoryListing {
  const dirPath = rawDirPath.replace(/^\/+|\/+$/g, "");
  const root = treeOf(entries);
  const cases = detectOpenFoamCases(entries);

  let node: DirectoryNode | undefined = root;
  if (dirPath) {
    for (const part of dirPath.split("/").filter(Boolean)) {
      node = node?.directories.get(part);
      if (!node) break;
    }
  }
  if (!node) {
    return {
      path: dirPath,
      directories: [],
      files: [],
      readmePath: null,
      isOpenFoamCase: false,
    };
  }

  const directories = [...node.directories.values()]
    .sort((a, b) => a.name.localeCompare(b.name))
    .map((dir) => ({
      name: dir.name,
      path: dir.path,
      isOpenFoamCase: cases.has(dir.path),
    }));

  const files = [...node.files].sort((a, b) => a.name.localeCompare(b.name));
  const readme = files.find((f) => f.name.toLowerCase() === "readme.md")?.path ?? null;

  return {
    path: dirPath,
    directories,
    files,
    readmePath: readme,
    isOpenFoamCase: cases.has(dirPath),
  };
}

export function pathBreadcrumbs(path: string): { name: string; path: string }[] {
  const parts = path.split("/").filter(Boolean);
  const crumbs: { name: string; path: string }[] = [];
  let acc = "";
  for (const part of parts) {
    acc = acc ? `${acc}/${part}` : part;
    crumbs.push({ name: part, path: acc });
  }
  return crumbs;
}
