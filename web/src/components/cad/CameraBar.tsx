import type { CameraPreset } from "./three/views";
import { COMMAND_KEYS } from "./viewportKeys";

const BUTTONS: { id: CameraPreset; label: string; title: string }[] = [
  { id: "iso", label: "Iso", title: "Isometric" },
  { id: "front", label: "Front", title: "Front" },
  { id: "right", label: "Side", title: "Right" },
  { id: "top", label: "Top", title: "Top" },
  { id: "back", label: "Rear", title: "Back" },
];

export function CameraBar({ active, disabled, onSelect }: {
  active: CameraPreset;
  disabled: boolean;
  onSelect: (preset: CameraPreset) => void;
}) {
  return (
    <div className="cad-seg-bar" role="group" aria-label="Camera orientation">
      {BUTTONS.map(({ id, label, title }) => (
        <button
          key={id}
          type="button"
          title={`${title} (${COMMAND_KEYS[id]})`}
          className={`cad-seg-btn ${active === id ? "is-active" : ""}`}
          aria-pressed={active === id}
          disabled={disabled}
          onClick={() => onSelect(id)}
        >
          {label}
        </button>
      ))}
    </div>
  );
}
