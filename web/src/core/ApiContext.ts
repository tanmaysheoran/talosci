import { createContext, useContext } from "react";
import type { ApiClient } from "./api";

export const ApiContext = createContext<ApiClient | null>(null);

export function useApiClient(): ApiClient {
  const client = useContext(ApiContext);
  if (client === null) throw new Error("The workbench requires an API client.");
  return client;
}
