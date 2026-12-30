function findPathToBlock(node, targetId, modName, role) {
  if (!node || typeof node !== "object") return null;
  if (
    (targetId && node.id === targetId) ||
    (role && node.content?.mod === modName && node.content?.props?.role === role)
  ) {
    return [node];
  }
  for (const child of Array.isArray(node.children) ? node.children : []) {
    const subPath = findPathToBlock(child, targetId, modName, role);
    if (subPath) return [node, ...subPath];
  }
  return null;
}

export function blockVisible(root, blockId, modName, missing = true) {
  const chain = findPathToBlock(root, blockId, modName, blockId);
  if (!chain) return missing;
  for (let i = 0; i < chain.length; i++) {
    const node = chain[i];
    if (node.hidden === true) return false;
    if (typeof node.size?.px === "number" && node.size.px <= 0) return false;
    if (node.type === "stack" && chain[i + 1]) {
      const activeId = node.active ?? node.children?.[0]?.id;
      if (activeId && chain[i + 1].id !== activeId) return false;
    }
  }
  return true;
}

// Check the layout itself. A persisted flag can outlive its dock or its entire layout.
export const hasUsageDock = (root) => blockVisible(root, "usage-dock", "ork-amp", false);
