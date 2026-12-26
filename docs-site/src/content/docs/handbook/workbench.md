---
title: Workbench & review
description: How snapshots, 3D model views, runs, pinned comments and merge checks come together for reviewing an engineering change.
sidebar:
  order: 14
---

The browser puts snapshots, model views, runs and review comments together. Start it for a local project with `talos ui`, or host multiple projects with `talos serve`. The hosted service can use accounts, repository roles and single sign-on.

![TalosCI pull request with CAD review comments, checks and merge status](/media/shot-pr.jpg)

## Work with lists and menus

Right-click a file, folder, branch, commit, tag, lock, project, pull request, run, changed parameter or 3D part to see what you can do with it. The **⋯** button on the row opens the same menu, and so does a long press on a touch screen. Hold Shift while right-clicking for the browser's own menu.

An action that your role never allows is absent. An action that is unavailable right now is gray and gives the reason, such as a lock held by someone else.

| Do this | With |
| --- | --- |
| Select a row, a range or separate rows | Click, Shift+click, Ctrl+click (Cmd on macOS) |
| Move the selection | Up and Down. Add Shift to extend it. |
| Select everything or clear the selection | Ctrl+A, Escape |
| Open the row or its menu | Enter, Shift+F10 |
| Rename or delete a file | F2, Delete |
| Filter the current list | `/` |
| Jump to a page, file, branch, commit or project | Ctrl+K, or `t` for files only |
| Go to Code, Pulls, Actions, Branches or Compare | `g` then `c`, `p`, `a`, `b` or `d` |
| Step through parameter changes in a review | `n` and `p` |
| See all shortcuts for the page | `?` |

Click a column heading to sort. Workbench remembers the order for each kind of list in your browser.

## Rename, move and delete files

Open the branch in **Code** and right-click the file or folder. Rename, move, duplicate and delete each create a commit, so you can review them and return to an earlier snapshot. Large binary files keep their exact bytes. These actions work at the tip of a branch you can write to. They stop if the destination already exists or if someone else locked the file.

One commit can hold 100 changes from the browser. A rename counts as two. For more, use the CLI. Workbench cannot rename or delete symbolic links.

With `talos ui`, a commit made in the browser changes the project history and leaves your project folder as it is. Afterwards `talos status` lists the new path as deleted and the old one as untracked. Run `talos restore <new path>` to write the committed file to the folder, then remove the old file yourself. Do this before you run `talos add`, or the next commit can undo the change.

Select several files to copy their paths, download them, lock them or move them together.

## Remove or delete a local project

In `talos ui`, go to **Projects** and right-click the project. Check the full path, especially if two folders have the same name.

- **Remove from Workbench** clears the entry from the list. You can do this after moving or deleting the folder. If the folder still exists, use **Open repository** or `talos ui --repo /path/to/project` to add it again.
- **Delete project and files** permanently deletes the entire local folder. That includes the `.talos` history, uncommitted edits, untracked files and ignored files. Back up anything you need first. Type the project name to confirm. Other copies and remote repositories are separate.

Both actions require a connection from the same machine. You can remove a missing project from the list. Permanent deletion is available on Linux and macOS for standalone local folders. Finish any active runs and pending operations and release path locks first. Workbench refuses to delete linked worktrees, folders with nested repositories, and protected locations.

`talos serve` discovers projects under its data directory and does not offer these local actions.

## Review a change from branch to merge

1. Create a branch for the design and lock shared binary CAD paths when appropriate.
2. Stage and commit the revision. Run the relevant pipeline profile and open a pull request against the baseline.
3. Compare geometry side by side or as an overlay. Pin a comment to an XYZ location, then compare gate results and any forces or lap traces the installed plugins provide.
4. Resolve conflicts and meet project approval and CI rules. Merge the accepted revision. Configured webhooks can notify the team.

A pinned review can keep old snapshots live during GC. A generated design report brings selected metrics, changes and provenance together for review outside Workbench.

<span class="source-note">python/talos_ci/server/ · python/talos_ci/report/ · web/src/</span>

## Views from plugins

Lap replay, CFD studies, convergence charts and aero metrics come from plugins installed on the server. The Workbench asks the server which plugins it has, then loads their prebuilt views. Without a plugin, its views are hidden and the rest of the review works as usual. Restart the server after installing or removing one.

These views come only from packages the server's operator installed. Files in a project cannot add code to the Workbench.

## Review a release

Use Commits to search messages, authors, tags or IDs. **Times** switches dates between your time zone, UTC and [the author's clock](/reference/cli/#dates-and-time-zones), and the date filter starts at midnight UTC. Filter by a file path to inspect its history and download a version that contains it. Select two commits to compare them. On the Branches page, right-click a branch to compare, merge, tag, rename or safely delete it, according to your role. Release tags, locks and recent reference movements are on the same page. Compare text patches alongside engineering differences and select a merge strategy. Resolve overlapping text edits manually or select a complete side for binary artifacts.

After a branch update, check the latest head, reviews and validation runs before merging. Rewritten inputs require fresh validation. Local staging, stash, reset, amend and rebase stay in the CLI and Python API. Native 3D scenes offer a [parts list](/modelling/models-and-formats/#work-with-parts), wireframe and live triangle, vertex, part and dimension readouts. New projects default to an empty repository.
