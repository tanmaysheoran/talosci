---
title: Workbench & review
description: How snapshots, 3D model views, runs, pinned comments and merge checks come together for reviewing an engineering change.
sidebar:
  order: 14
---

The browser puts snapshots, model views, runs and review comments together. Start it for a local project with `talos ui`, or host multiple projects with `talos serve`. The hosted service can use accounts, repository roles and single sign-on.

![TalosCI pull request with CAD review comments, checks and merge status](/media/shot-pr.jpg)

## Review a change from branch to merge

1. Create a branch for the design and lock shared binary CAD paths when appropriate.
2. Stage and commit the revision. Run the relevant pipeline profile and open a pull request against the baseline.
3. Compare geometry side by side or as an overlay. Pin a comment to an XYZ location, then compare forces, lap traces and gate results.
4. Resolve conflicts and meet project approval and CI rules. Merge the accepted revision. Configured webhooks can notify the team.

A pinned review can keep old snapshots live during GC. A generated design report brings selected metrics, changes and provenance together for review outside Workbench.

<span class="source-note">python/talos_ci/server/ · python/talos_ci/report/ · web/src/</span>
