import React, { createContext, useContext, useEffect, useMemo, useState, type ComponentType } from "react";
import { appRoot, type ApiClient, type ReportFormat, type RunEvent, type RunRecord } from "../core/api";
import { addPluginStylesheet, loadPlugins, NO_PLUGINS, type LoadedPlugins } from "../core/plugins";
import type {
  CircuitDiffRow, EnrichedDiffPayload, ForceSample, MetricDelta, ResidualSample, SurfaceFieldBundle, TraceDiffPoint,
} from "../types";
import { installWorkbenchHost } from "./workbenchHost";

export interface WorkbenchPlugins {
  lapsim: {
    ReplayViewer: ComponentType<{
      client: ApiClient;
      repo: string;
      comparison: { base: string; head: string };
      version?: number;
    }>;
    TrackVehiclePreview: ComponentType<{ rev: string; path: string }>;
    CircuitsBand: ComponentType<{
      id?: string;
      circuits: CircuitDiffRow[];
      weightedLap: MetricDelta | null;
      selectedCircuit: string;
      onSelectCircuit: (circuit: string) => void;
      activeTrace: TraceDiffPoint[];
      loading: boolean;
    }>;
  };
  openfoam: {
    CfdStudyDialog: ComponentType<{
      open: boolean;
      kind: "stl_cfd" | "openfoam_case";
      rev: string;
      path: string;
      defaultUnits?: "auto" | "mm" | "cm" | "m" | "in";
      onClose: () => void;
    }>;
    CaseSummaryCard: ComponentType<{ rev: string; path: string }>;
    RunResults: ComponentType<{
      run: RunRecord;
      stages: Array<{ stage: string; outputs?: Record<string, string> }>;
      events: RunEvent[];
      live: boolean;
      renderField: (field: SurfaceFieldBundle, label: string) => React.ReactNode;
    }>;
    ConvergenceCharts: ComponentType<{
      residuals: ResidualSample[];
      forces: ForceSample[];
      live?: boolean;
    }>;
    extractTelemetrySeries: (
      events: Array<{ type?: string; meta?: Record<string, unknown> }>,
    ) => { residuals: ResidualSample[]; forces: ForceSample[] };
  };
  motorsport: {
    AeroMetrics: ComponentType<{ diff: EnrichedDiffPayload }>;
  };
}

export type PluginId = keyof WorkbenchPlugins;

export interface PluginsContextValue extends LoadedPlugins {
  loading: boolean;
}

export const PluginsContext = createContext<PluginsContextValue>({ ...NO_PLUGINS, loading: false });

export const PluginsProvider: React.FC<{ client: ApiClient; children: React.ReactNode }> = ({
  client,
  children,
}) => {
  const [loaded, setLoaded] = useState<{ client: ApiClient; plugins: LoadedPlugins } | null>(null);

  useEffect(() => {
    let current = true;
    installWorkbenchHost();
    loadPlugins(client, {
      root: appRoot(),
      importModule: (url) => import(/* @vite-ignore */ url),
      addStylesheet: addPluginStylesheet,
    })
      .catch(() => NO_PLUGINS)
      .then((plugins) => {
        for (const [id, message] of Object.entries(plugins.errors)) {
          console.error(`Workbench plugin ${id} was not loaded: ${message}`);
        }
        if (current) setLoaded({ client, plugins });
      });
    return () => {
      current = false;
    };
  }, [client]);

  const value = useMemo<PluginsContextValue>(
    () => loaded?.client === client
      ? { ...loaded.plugins, loading: false }
      : { ...NO_PLUGINS, loading: true },
    [client, loaded],
  );
  return <PluginsContext.Provider value={value}>{children}</PluginsContext.Provider>;
};

export function usePlugins(): PluginsContextValue {
  return useContext(PluginsContext);
}

export function usePlugin<Id extends PluginId>(id: Id): Partial<WorkbenchPlugins[Id]> {
  return (usePlugins().exports[id] ?? {}) as Partial<WorkbenchPlugins[Id]>;
}

export function useReportFormats(client: ApiClient): readonly ReportFormat[] {
  const { installed } = usePlugins();
  return client.reportFormats ?? (installed.has("motorsport") ? ["markdown", "fsae_design"] : ["markdown"]);
}
