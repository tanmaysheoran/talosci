const paths = {
  "activity": "M3 12h4l3-7 4 14 3-7h4",
  "branch": "M6 7.5v9m12-9A6 6 0 0 1 12 13H6m0-5.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4Zm0 13a2 2 0 1 0 0-4 2 2 0 0 0 0 4Zm12-13a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
  "chevron": "m9 5 7 7-7 7",
  "close": "m6 6 12 12M18 6 6 18",
  "dag": "M7 8v8m2-10h6M9 18h6M5 4h4v4H5zM5 16h4v4H5zM15 10V4h4v4h-4m0 8h4v4h-4z",
  "diff": "M13 3H5v18h14V9Zm0 0v6h6M8 12h8m-4-4v8m-4 2h8",
  "dock-left": "M3 4h18v16H3zm9 0v16",
  "dock-tab": "M4 5h16v14H4zm0 5h16M9 5v5",
  "file": "M13 3H5v18h14V9Zm0 0v6h6M8 13h8m-8 4h6",
  "float": "M4 8V5h15v11h-3M4 10h11v9H4z",
  "folder": "M3 6h7l2 3h9v10H3z",
  "grip": "M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01",
  "link": "m10 14 4-4m-6 6-1 1a4 4 0 0 1-6-5l4-4a4 4 0 0 1 6 0m2 8a4 4 0 0 0 6 0l4-4a4 4 0 0 0-6-5l-1 1",
  "moon": "M20.5 15a9 9 0 0 1-11.4-11.5A9 9 0 1 0 20.5 15Z",
  "plus": "M12 5v14M5 12h14",
  "replay": "M4 5v5h5m-5 0a8 8 0 1 1 0 5m7-6 5 3-5 3z",
  "split-below": "M3 4h18v16H3zm0 8h18",
  "split-right": "M3 4h18v16H3zm9 0v16",
  "sun": "M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5m-2.5 7a4.5 4.5 0 1 0-9 0 4.5 4.5 0 0 0 9 0Z",
  "swap": "M4 8h15m-4-4 4 4-4 4m5 4H5m4-4-4 4 4 4",
  "user": "M4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2m-4-14a4 4 0 1 0-8 0 4 4 0 0 0 8 0Z",
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none"
    stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round">
    <path d={paths[name]} />
  </svg>;
}
