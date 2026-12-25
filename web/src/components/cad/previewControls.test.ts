import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { PreviewControl } from "../../core/useMeshPreview";
import { EmptyViewport, PreviewDetailControl, PreviewProgress, SurfaceColorControl } from "./PreviewControls";

const control = (change: Partial<PreviewControl> = {}): PreviewControl => ({
  detail: "auto", setDetail: () => undefined, refining: false, error: null, retry: () => undefined, limited: false, ...change,
});

describe("preview controls", () => {
  it("offers the four detail levels and marks the selected one", () => {
    const html = renderToStaticMarkup(createElement(PreviewDetailControl, { control: control({ detail: "high" }) }));
    expect([...html.matchAll(/aria-pressed="(true|false)">([^<]+)/g)].map(([, pressed, label]) => [label, pressed])).toEqual([
      ["Auto", "false"], ["Standard", "false"], ["High", "true"], ["Original", "false"],
    ]);
  });

  it("offers source and neutral surface colors", () => {
    const html = renderToStaticMarkup(createElement(SurfaceColorControl, { value: "neutral", onChange: () => undefined }));
    expect(html).toContain('aria-label="Surface color"');
    expect(html).toMatch(/aria-pressed="false">Source colors.*aria-pressed="true">Neutral/);
  });

  it("reports progress, failures and unavailable originals", () => {
    const progress = (change: Partial<PreviewControl>) =>
      renderToStaticMarkup(createElement(PreviewProgress, { control: control(change) }));
    expect(progress({})).toBe("");
    expect(progress({ refining: true, limited: true })).toContain("Loading more detail");
    expect(progress({ error: "offline" })).toMatch(/Could not load more detail: offline.*Retry/);
    expect(progress({ detail: "original", limited: true })).toContain("preview limit");
    expect(progress({ detail: "standard", limited: true })).toBe("");
  });

  it("shows why nothing could be loaded", () => {
    const empty = (props: Parameters<typeof EmptyViewport>[0]) => renderToStaticMarkup(createElement(EmptyViewport, props));
    expect(empty({ loading: true })).toContain("Loading geometry");
    expect(empty({ loading: false, meshPath: "a.stl", error: "offline", onRetry: () => undefined })).toMatch(/role="alert".*offline.*Retry/);
    expect(empty({ loading: false, meshPath: "a.stl" })).toContain("could not be decoded");
  });
});
