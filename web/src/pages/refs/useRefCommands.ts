import { useMemo } from "react";
import { useHref, useNavigate } from "react-router";
import { commitsPath, comparePath, pullsPath, treePath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useFormDialog } from "../../components/ui/FormDialog";
import { useNotice } from "../../components/ui/Notice";
import type { RefCommands, RefPermissions } from "../../core/actions/commitActions";
import { useCopy } from "../../core/copy";

export function useRefCommands() {
  const { repo, branches, snapshots, defaultBranch, canWrite, refresh } = useRepo();
  const { client, staticDemo, mode } = useSession();
  const navigate = useNavigate();
  const root = useHref("/");
  const ask = useFormDialog();
  const notify = useNotice();
  const copy = useCopy();
  const mutable = canWrite && !staticDemo && Boolean(client.mutate);

  const permissions = useMemo<RefPermissions>(() => ({
    defaultBranch,
    canOpenFiles: !staticDemo,
    canCompare: !staticDemo,
    canWrite: mutable,
  }), [defaultBranch, staticDemo, mutable]);

  const send = async <T,>(path: string, body?: unknown, method = "POST"): Promise<T> => {
    const result = await client.mutate!<T>(repo, path, body, method);
    refresh();
    return result;
  };

  const compareOptions = (ref: string) => {
    const tags = (snapshots?.snapshots ?? []).flatMap(({ tags }) => tags);
    return [
      ...branches.map(({ name }) => ({ value: name, label: name })),
      ...tags.map((name) => ({ value: name, label: `tag ${name}` })),
      ...(snapshots?.snapshots ?? []).map(({ id, message }) => ({ value: id, label: `${id.slice(0, 10)} ${message.slice(0, 50)}` })),
    ].filter(({ value }, index, all) => value !== ref && all.findIndex((other) => other.value === value) === index);
  };

  const commands: RefCommands = {
    openFiles: (rev) => void navigate(treePath(repo, rev)),
    copy,
    compare: (base, head) => void navigate(comparePath(repo, base, head)),
    compareWith: (ref) => {
      const options = compareOptions(ref);
      return ask({
        title: "Compare",
        description: `Head: ${ref.length === 64 ? ref.slice(0, 10) : ref}`,
        fields: [{
          name: "base",
          label: "Base",
          mono: true,
          options,
          initial: options.some(({ value }) => value === defaultBranch) ? defaultBranch : options[0]?.value,
        }],
        submitLabel: "Compare",
        onSubmit: async ({ base }) => {
          if (!base) throw new Error("There is nothing else to compare with.");
          void navigate(comparePath(repo, base, ref));
        },
      });
    },
    newBranch: (start) => ask({
      title: "New branch",
      description: `From ${start.length === 64 ? start.slice(0, 10) : start}`,
      fields: [{ name: "name", label: "Name", required: true, mono: true }],
      submitLabel: "Create branch",
      onSubmit: async (values) => {
        const name = values.name.trim();
        await send("branches", { name, start });
        notify(`Created ${name}.`);
      },
    }),
    createTag: (revision) => ask({
      title: "New tag",
      description: `At ${revision.length === 64 ? revision.slice(0, 10) : revision}`,
      fields: [
        { name: "name", label: "Name", required: true, mono: true },
        { name: "message", label: "Message", placeholder: "Optional" },
      ],
      submitLabel: "Add tag",
      onSubmit: async (values) => {
        const name = values.name.trim();
        await send("tags", { name, revision, message: values.message.trim() || null });
        notify(`Created tag ${name}.`);
      },
    }),
  };

  return {
    ...commands,
    permissions,
    restricted: mode === "server",
    send,
    openCommits: (ref: string) => void navigate(commitsPath(repo, ref)),
    openChanges: (parent: string, id: string) => void navigate(comparePath(repo, parent, id)),
    openPull: (source: string, target: string) =>
      void navigate(`${pullsPath(repo)}?new=1&source=${encodeURIComponent(source)}&target=${encodeURIComponent(target)}`),
    commitUrl: (id: string) => new URL(
      root.replace(/\/$/, "") + treePath(repo, id),
      window.location.href,
    ).toString(),
  };
}
