import React, { createContext, useContext, useEffect, useState } from "react";
import type { JumpRepo } from "./results";

const Current = createContext<JumpRepo | null>(null);
const Publish = createContext<(repo: JumpRepo | null) => void>(() => undefined);

export const JumpRepoProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [repo, setRepo] = useState<JumpRepo | null>(null);
  return (
    <Publish.Provider value={setRepo}>
      <Current.Provider value={repo}>{children}</Current.Provider>
    </Publish.Provider>
  );
};

export function useJumpRepo(): JumpRepo | null {
  return useContext(Current);
}

export function usePublishJumpRepo(repo: JumpRepo): void {
  const publish = useContext(Publish);
  useEffect(() => {
    publish(repo);
    return () => publish(null);
  }, [publish, repo]);
}
