import React, { useCallback, useState } from "react";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { ErrorState } from "../components/ui/StatusMessage";
import { useResource } from "../core/useResource";
import { AuditLedgerPage } from "./AuditLedgerPage";

export const RepoAuditPage: React.FC = () => {
  const { client } = useSession();
  const { repo, version } = useRepo();
  const [actor, setActor] = useState("");
  const load = useCallback(() => client.audit(repo, actor), [client, repo, actor, version]);
  const res = useResource(load);

  if (res.error) {
    return (
      <div className="page-container gh-page">
        <ErrorState title="Could not load audit ledger" message={res.error} onRetry={res.reload} />
      </div>
    );
  }

  return (
    <AuditLedgerPage
      audit={res.data}
      loading={res.loading}
      actorFilter={actor}
      onActorFilterChange={setActor}
    />
  );
};
