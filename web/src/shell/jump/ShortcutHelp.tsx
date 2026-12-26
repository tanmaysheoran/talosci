import React from "react";
import { COMMAND_KEYS, type ViewportCommand } from "../../components/cad/viewportKeys";
import { Dialog } from "../../components/ui/Dialog";
import { comboLabel, useShortcutList } from "../../core/shortcuts";

const LIST_KEYS: [string, string][] = [
  ["↑ ↓", "Move between rows"],
  ["Shift+↑ ↓", "Extend the selection"],
  [comboLabel("mod+a"), "Select all"],
  ["Enter", "Open"],
  ["F2", "Rename"],
  ["Delete", "Delete"],
  ["Shift+F10", "Row menu"],
];

const VIEWER_COMMANDS: [ViewportCommand[], string][] = [
  [["front", "right", "top"], "Front, right, top view"],
  [["back", "left", "bottom"], "Opposite side"],
  [["iso"], "Isometric view"],
  [["fit"], "Fit all"],
  [["focus"], "Focus selection"],
  [["wireframe"], "Wireframe"],
  [["hide"], "Hide (engineering viewer)"],
  [["hideOthers"], "Hide others (engineering viewer)"],
  [["showAll"], "Show all (engineering viewer)"],
  [["grid"], "Grid (CAD viewport)"],
  [["legality"], "Legality (CAD viewport)"],
];

const VIEWER_KEYS: [string, string][] = VIEWER_COMMANDS.map(([commands, what]) => [
  commands.map((command) => COMMAND_KEYS[command]).join(", "),
  what,
]);

function Keys({ title, rows }: { title: string; rows: [string, string][] }) {
  return (
    <table className="data-table shortcut-table">
      <thead>
        <tr><th colSpan={2}>{title}</th></tr>
      </thead>
      <tbody>
        {rows.map(([keys, what]) => (
          <tr key={`${keys} ${what}`}>
            <td><kbd>{keys}</kbd></td>
            <td>{what}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export const ShortcutHelp: React.FC<{ open: boolean; onClose: () => void }> = ({ open, onClose }) => {
  const registered = useShortcutList();
  return (
    <Dialog open={open} title="Keyboard shortcuts" onClose={onClose}>
      <Keys title="This page" rows={registered.map(({ combo, description }) => [comboLabel(combo), description])} />
      <Keys title="Lists" rows={LIST_KEYS} />
      <Keys title="3D viewer" rows={VIEWER_KEYS} />
    </Dialog>
  );
};
