import { memo, useCallback } from "react";
import { blobPath, treePath } from "../../app/paths";
import { useSession } from "../../app/SessionContext";
import { MarkdownDocument } from "../../components/ui/MarkdownDocument";
import { useResource } from "../../core/useResource";

export const ReadmePanel = memo(function ReadmePanel({ repo, rev, snapshot, path, folder, existingPaths }: {
  repo: string;
  rev: string;
  snapshot: string;
  path: string;
  folder: string;
  existingPaths: ReadonlySet<string>;
}) {
  const { client } = useSession();
  const load = useCallback(
    async () => (await client.file(repo, snapshot, path)).data.text(),
    [client, repo, snapshot, path],
  );
  const { data } = useResource(load);

  const resolveHref = useCallback((href: string) => {
    if (!href || href.startsWith("#") || /^[a-z]+:/i.test(href)) return href;
    const [rawPath, hash] = href.split("#", 2);
    const parts = folder.split("/").filter(Boolean);
    for (const segment of rawPath.split("/")) {
      if (!segment || segment === ".") continue;
      if (segment === "..") parts.pop();
      else parts.push(segment);
    }
    const target = parts.join("/");
    const resolved = existingPaths.has(target) ? blobPath(repo, rev, target) : treePath(repo, rev, target);
    return hash ? `${resolved}#${hash}` : resolved;
  }, [repo, rev, folder, existingPaths]);

  if (!data) return null;
  return (
    <section className="section-panel readme-card">
      <div className="section-panel-head">
        <span className="section-panel-title mono">{path}</span>
      </div>
      <div className="readme-body">
        <MarkdownDocument source={data} resolveHref={resolveHref} />
      </div>
    </section>
  );
});
