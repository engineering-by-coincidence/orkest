function walkTree(node, matchFn) {
  if (!node || typeof node !== "object") return null;
  const items = Array.isArray(node) ? node : (!matchFn(node) && node.childrenList) || null;
  if (!items) return matchFn(node) ? node : null;
  for (const child of items) {
    const hit = walkTree(child, matchFn);
    if (hit) return hit;
  }
  return null;
}

export const findElementById = (node, id) => walkTree(node, (n) => n.elementId === id);
export const findNodeWithChildText = (node, text) => walkTree(node, (n) => (n.childrenList || []).includes(text));
export const findParentOfId = (node, id) =>
  walkTree(node, (n) => (n.childrenList || []).some((c) => c && typeof c === "object" && c.elementId === id));

export function collectAttrValues(node, attrName, out = []) {
  if (!node || typeof node !== "object") return out;
  if (Array.isArray(node)) {
    for (const item of node) collectAttrValues(item, attrName, out);
    return out;
  }
  if (node.attrs && attrName in node.attrs) out.push(node.attrs[attrName]);
  for (const child of node.childrenList || []) collectAttrValues(child, attrName, out);
  return out;
}
