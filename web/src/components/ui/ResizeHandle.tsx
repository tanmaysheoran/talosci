import React, { useRef, useState } from "react";

interface ResizeHandleProps {
  orientation: "vertical" | "horizontal";
  onDragDelta: (deltaPx: number) => void;
  onDoubleClickReset?: () => void;
  ariaLabel: string;
}

/**
 * Desktop-grade drag splitter with pointer capture (`emil-design-eng` pattern):
 * 1px visual hairline with a generous 9px hit area, instant accent highlight on drag,
 * and double-click to reset to default proportions.
 */
export const ResizeHandle: React.FC<ResizeHandleProps> = ({
  orientation,
  onDragDelta,
  onDoubleClickReset,
  ariaLabel,
}) => {
  const [dragging, setDragging] = useState(false);
  const lastPosRef = useRef<number>(0);

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    lastPosRef.current = orientation === "vertical" ? e.clientX : e.clientY;
    setDragging(true);
    document.body.style.cursor = orientation === "vertical" ? "col-resize" : "row-resize";
    document.body.style.userSelect = "none";
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    const cur = orientation === "vertical" ? e.clientX : e.clientY;
    const delta = cur - lastPosRef.current;
    if (delta !== 0) {
      lastPosRef.current = cur;
      onDragDelta(delta);
    }
  };

  const endDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragging) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    setDragging(false);
    document.body.style.cursor = "";
    document.body.style.userSelect = "";
  };

  return (
    <div
      role="separator"
      aria-orientation={orientation}
      aria-label={ariaLabel}
      title="Drag to resize · Double-click to reset"
      className={`splitter splitter-${orientation === "vertical" ? "v" : "h"} ${
        dragging ? "is-dragging" : ""
      }`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onDoubleClick={onDoubleClickReset}
    />
  );
};
