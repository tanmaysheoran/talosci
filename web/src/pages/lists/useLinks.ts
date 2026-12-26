import { useCallback } from "react";
import { useHref, useNavigate } from "react-router";

export function useLinks() {
  const navigate = useNavigate();
  const root = useHref("/");
  const href = useCallback(
    (path: string) => new URL(root.replace(/\/$/, "") + path, window.location.href).toString(),
    [root],
  );
  const go = useCallback((path: string) => void navigate(path), [navigate]);
  const newTab = useCallback((path: string) => void window.open(href(path), "_blank", "noopener,noreferrer"), [href]);
  return { href, go, newTab };
}
