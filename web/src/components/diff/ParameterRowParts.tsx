import type React from "react";
import { humanizeIdentifier, humanizeKeyPath } from "../../core/formatLabel";
import type { ListRowProps } from "../../core/useListSelection";
import type { ParamDiff } from "../../types";
import { MenuButton, type OpenMenu } from "../ui/Menu";

export interface RowAccess extends ListRowProps {
  onContextMenu: React.MouseEventHandler;
  menu: () => OpenMenu;
}

export interface ParamRowProps {
  filePath: string;
  leaf: string;
  inGroup: boolean;
  diff: ParamDiff;
  fileMaxAbsPct: number;
  access: RowAccess;
  highlighted?: boolean;
  onActivateGrid?: (id: string) => void;
}

export function displayParamLabel(leaf: string, inGroup: boolean): string {
  return inGroup ? humanizeIdentifier(leaf) : humanizeKeyPath(leaf);
}

export function ParamRowFrame({ diff, access, className, onActivate, children }: {
  diff: ParamDiff;
  access: RowAccess;
  className: string;
  onActivate?: () => void;
  children: React.ReactNode;
}) {
  const { menu: _menu, onClick, ...rest } = access;
  return (
    <tr
      {...rest}
      className={className}
      data-key={diff.key_path}
      onClick={(event) => {
        onClick(event);
        if (!event.ctrlKey && !event.metaKey && !event.shiftKey) onActivate?.();
      }}
    >
      {children}
    </tr>
  );
}

export function KeyCell({ diff, access, label, open, onToggle }: {
  diff: ParamDiff;
  access: RowAccess;
  label: string;
  open?: boolean;
  onToggle?: () => void;
}) {
  const name = (
    <>
      {diff.change === "added" && <span className="param-gutter param-gutter--added" aria-label="Added">+</span>}
      {diff.change === "removed" && <span className="param-gutter param-gutter--removed" aria-label="Removed">−</span>}
      <span className="param-key" title={diff.key_path}>{label}</span>
    </>
  );
  return (
    <td className="param-col-key">
      <MenuButton label={`Actions for ${diff.key_path}`} build={access.menu} />
      {onToggle ? (
        <button
          type="button"
          className="param-expand-btn"
          aria-expanded={open}
          onClick={(event) => {
            event.stopPropagation();
            onToggle();
          }}
        >
          <span className="param-caret" aria-hidden="true">{open ? "▾" : "▸"}</span>
          {name}
        </button>
      ) : name}
    </td>
  );
}
