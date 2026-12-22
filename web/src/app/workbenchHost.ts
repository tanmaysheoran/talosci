import * as React from "react";
import { useNavigate } from "react-router";
import { DeltaBar } from "../components/diff/ParameterDiffTable";
import { Dialog } from "../components/ui/Dialog";
import { Icon } from "../components/ui/Icon";
import { ResizeHandle } from "../components/ui/ResizeHandle";
import { humanizeCircuit, humanizeIdentifier } from "../core/formatLabel";
import { useResource } from "../core/useResource";
import { runPath } from "./paths";
import { useRepo } from "./RepoContext";
import { useSession } from "./SessionContext";

const host = Object.freeze({
  React,
  useRepo,
  useSession,
  useResource,
  Dialog,
  ResizeHandle,
  Icon,
  DeltaBar,
  humanizeCircuit,
  humanizeIdentifier,
  useNavigate,
  runPath,
});

declare global {
  var TalosWorkbench: typeof host | undefined;
}

export function installWorkbenchHost(): void {
  globalThis.TalosWorkbench ??= host;
}
