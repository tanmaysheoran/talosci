import { Fragment } from "react";
import { Link } from "react-router";
import { treePath } from "../../app/paths";
import { useSession } from "../../app/SessionContext";
import { pathBreadcrumbs } from "../../core/tree";

export function PathBreadcrumbs({ label, repo, rev, path }: {
  label: string;
  repo: string;
  rev: string;
  path: string;
}) {
  const name = useSession().projects.find(({ id }) => id === repo)?.name ?? repo;
  const crumbs = pathBreadcrumbs(path);
  return (
    <nav className="breadcrumbs" aria-label={label}>
      <Link to={treePath(repo, rev)} className="crumb-link mono">{name}</Link>
      {crumbs.map((crumb, index) => (
        <Fragment key={crumb.path}>
          <span className="crumb-sep" aria-hidden="true">/</span>
          {index === crumbs.length - 1 ? (
            <span className="crumb-current mono">{crumb.name}</span>
          ) : (
            <Link to={treePath(repo, rev, crumb.path)} className="crumb-link mono">{crumb.name}</Link>
          )}
        </Fragment>
      ))}
    </nav>
  );
}
