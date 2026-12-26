import React, { useMemo } from "react";
import { humanizeKeyPath } from "../../core/formatLabel";
import type { FileDiff } from "../../types";
import { MenuButton, useMenu, type OpenMenu } from "../ui/Menu";
import { formatPct, largestPctDiff, type PrefixGroup } from "./parameterDiff";
import { rowId } from "./parameterOrder";
import { ParamRow } from "./ParameterRow";
import type { RowAccess } from "./ParameterRowParts";

interface FileGroupProps {
  file: FileDiff;
  groups: PrefixGroup[];
  isOpen: boolean;
  onToggle: () => void;
  menu: () => OpenMenu;
  access: (id: string) => RowAccess;
  highlightedId: string | null;
  onActivateGrid: (id: string) => void;
}

export const FileParamGroup: React.FC<FileGroupProps> = ({
  file,
  groups,
  isOpen,
  onToggle,
  menu,
  access,
  highlightedId,
  onActivateGrid,
}) => {
  const contextMenu = useMenu();
  const diffs = file.param_diffs ?? [];
  const largest = useMemo(() => largestPctDiff(diffs), [diffs]);
  const fileMaxAbsPct = largest ? Math.abs(largest.pct_delta as number) : 0;

  return (
    <section className="param-group">
      <div className="param-group-bar" onContextMenu={contextMenu.contextMenuHandler(menu)}>
        <button
          type="button"
          className="param-group-head"
          aria-expanded={isOpen}
          onClick={onToggle}
        >
          <span className="param-group-title">
            <span className="param-caret" aria-hidden="true">
              {isOpen ? "▾" : "▸"}
            </span>
            <span className="param-group-path" title={file.path}>
              {file.path}
            </span>
          </span>
          <span className="param-group-meta">
            <small>
              {diffs.length} {diffs.length === 1 ? "change" : "changes"}
            </small>
            {!isOpen && largest && typeof largest.pct_delta === "number" && (
              <small className="param-group-hint">
                · largest {humanizeKeyPath(largest.key_path, { compact: true })} {formatPct(largest.pct_delta)}
              </small>
            )}
          </span>
        </button>
        <MenuButton label={`Actions for ${file.path}`} build={menu} />
      </div>
      {isOpen && (
        <div className="param-table-wrap">
          <table className="param-table" role="grid" aria-multiselectable="true" aria-label={`${file.path} changes`}>
            <thead>
              <tr>
                <th scope="col" className="param-col-key">
                  Parameter
                </th>
                <th scope="col" className="param-col-num param-col-base">
                  Base
                </th>
                <th scope="col" className="param-col-num param-col-head">
                  Head
                </th>
                <th scope="col" className="param-col-num param-col-delta">
                  Δ
                </th>
                <th scope="col" className="param-col-num param-col-pct">
                  Δ%
                </th>
                <th scope="col" className="param-col-bar" aria-label="Magnitude" />
              </tr>
            </thead>
            {groups.map((group, idx) => (
              <tbody key={group.prefix ?? `__root_${idx}`}>
                {group.prefix !== null && (
                  <tr className="param-subhead">
                    <th colSpan={6} scope="colgroup" title={group.prefix}>
                      {humanizeKeyPath(group.prefix)}
                    </th>
                  </tr>
                )}
                {group.rows.map(({ leaf, diff }) => (
                  <ParamRow
                    key={diff.key_path}
                    filePath={file.path}
                    leaf={leaf}
                    inGroup={group.prefix !== null}
                    diff={diff}
                    fileMaxAbsPct={fileMaxAbsPct}
                    access={access(rowId(file.path, diff.key_path))}
                    highlighted={highlightedId === rowId(file.path, diff.key_path)}
                    onActivateGrid={onActivateGrid}
                  />
                ))}
              </tbody>
            ))}
          </table>
        </div>
      )}
    </section>
  );
};

