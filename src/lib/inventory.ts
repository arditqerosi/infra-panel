const CHANGED = "inventory-changed";

/** Tells the sidebar that a server or cluster was added, renamed or removed. */
export function inventoryChanged() {
  window.dispatchEvent(new Event(CHANGED));
}

export function onInventoryChanged(listener: () => void): () => void {
  window.addEventListener(CHANGED, listener);
  return () => window.removeEventListener(CHANGED, listener);
}
