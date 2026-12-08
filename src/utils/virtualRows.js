/** 固定行高列表的可见范围，保留上下缓冲以覆盖快速滚动。 */
export function getVirtualRows(
  count,
  rowHeight,
  viewportHeight,
  top,
  overscan = 8
) {
  const height = Math.max(rowHeight, viewportHeight);
  const offset = Math.max(0, Math.min(top, count * rowHeight - height));
  return {
    start: Math.max(0, Math.floor(offset / rowHeight) - overscan),
    end: Math.min(count, Math.ceil((offset + height) / rowHeight) + overscan),
  };
}

export function virtualRowPadding(start, end, count, rowHeight) {
  return {
    paddingTop: `${start * rowHeight}px`,
    paddingBottom: `${(count - end) * rowHeight}px`,
    overflowAnchor: 'none',
  };
}
