const paths = {
  "activity": "M3 12h4l3-7 4 14 3-7h4",
  "book": "M4 19.5A2.5 2.5 0 0 1 6.5 17H20M4 4.5A2.5 2.5 0 0 1 6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5z",
  "branch": "M6 7.5v9m12-9A6 6 0 0 1 12 13H6m0-5.5a2 2 0 1 0 0-4 2 2 0 0 0 0 4Zm0 13a2 2 0 1 0 0-4 2 2 0 0 0 0 4Zm12-13a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z",
  "check": "m5 13 4 4L19 7",
  "chevron": "m9 5 7 7-7 7",
  "clock": "M12 7v5l3 2m6-2a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z",
  "close": "m6 6 12 12M18 6 6 18",
  "code": "m8 7-5 5 5 5m8-10 5 5-5 5M14 4l-4 16",
  "commit": "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm0-12v6m0 6v6",
  "cube": "m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Zm0 9 8-4.5M12 12v9M12 12 4 7.5",
  "dag": "M7 8v8m2-10h6M9 18h6M5 4h4v4H5zM5 16h4v4H5zM15 10V4h4v4h-4m0 8h4v4h-4z",
  "diff": "M13 3H5v18h14V9Zm0 0v6h6M8 12h8m-4-4v8m-4 2h8",
  "download": "M12 4v11m0 0-4-4m4 4 4-4M4 19h16",
  "file": "M13 3H5v18h14V9Zm0 0v6h6M8 13h8m-8 4h6",
  "float": "M4 8V5h15v11h-3M4 10h11v9H4z",
  "folder": "M3 6h7l2 3h9v10H3z",
  "link": "m10 14 4-4m-6 6-1 1a4 4 0 0 1-6-5l4-4a4 4 0 0 1 6 0m2 8a4 4 0 0 0 6 0l4-4a4 4 0 0 0-6-5l-1 1",
  "lock": "M7 11V8a5 5 0 0 1 10 0v3M5 11h14v9H5z",
  "moon": "M20.5 15a9 9 0 0 1-11.4-11.5A9 9 0 1 0 20.5 15Z",
  "more": "M5 13a1 1 0 1 0 0-2 1 1 0 0 0 0 2Zm7 0a1 1 0 1 0 0-2 1 1 0 0 0 0 2Zm7 0a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z",
  "play": "m7 4 13 8-13 8V4Z",
  "plus": "M12 5v14M5 12h14",
  "replay": "M4 5v5h5m-5 0a8 8 0 1 1 0 5m7-6 5 3-5 3z",
  "search": "M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Zm10 2-4.35-4.35",
  "settings": "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm7.4-2.1 1.6-1.2-1.6-2.8-1.9.3a6.9 6.9 0 0 0-1.4-.8L15.4 6h-3.2l-.7 1.8a6.9 6.9 0 0 0-1.4.8l-1.9-.3-1.6 2.8 1.6 1.2a6.6 6.6 0 0 0 0 1.6l-1.6 1.2 1.6 2.8 1.9-.3c.4.3.9.6 1.4.8l.7 1.8h3.2l.7-1.8c.5-.2 1-.5 1.4-.8l1.9.3 1.6-2.8-1.6-1.2c.1-.5.1-1.1 0-1.6Z",
  "shield": "M12 3 4 6v6c0 5 3.4 8.5 8 9 4.6-.5 8-4 8-9V6l-8-3Z",
  "sun": "M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5m-2.5 7a4.5 4.5 0 1 0-9 0 4.5 4.5 0 0 0 9 0Z",
  "swap": "M4 8h15m-4-4 4 4-4 4m5 4H5m4-4-4 4 4 4",
  "terminal": "m5 7 5 5-5 5m7 0h7",
  "upload": "M12 16V5m0 0-4 4m4-4 4 4M4 19h16",
  "user": "M4 21v-2a5 5 0 0 1 5-5h6a5 5 0 0 1 5 5v2m-4-14a4 4 0 1 0-8 0 4 4 0 0 0 8 0Z",
  "warning": "M12 9v4m0 4h.01M10.3 3.9 2.6 17.5A2 2 0 0 0 4.3 20.5h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z",
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      aria-hidden="true"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d={paths[name]} />
    </svg>
  );
}
