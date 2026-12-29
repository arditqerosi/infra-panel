import { useEffect } from "react";
import { Store, useStore } from "@/lib/store";

interface State<T> {
  items: T[];
  /** False until the first load worked: `items` is then empty because nothing is known yet. */
  loaded: boolean;
  /** Why the last load failed. The items from before stay. */
  error: string | null;
}

/** One copy of a list that a service owns and every screen shares. Whoever writes loads it again. */
export class CachedList<T> {
  readonly state = new Store<State<T>>({ items: [], loaded: false, error: null });
  private newest: Promise<void> | null = null;

  constructor(private readonly load: () => Promise<T[]>) {}

  /** Loads it unless it is there or on its way. */
  readonly ensure = (): Promise<void> => {
    if (this.newest) return this.newest;
    return this.state.get().loaded ? Promise.resolve() : this.reload();
  };

  /** Always asks again: a load that began before a write may not have seen it. Never rejects. */
  readonly reload = (): Promise<void> => {
    const request: Promise<void> = this.load()
      .then(
        (items) => {
          if (this.newest === request) this.show(items);
        },
        (e) => {
          if (this.newest === request) this.state.set({ ...this.state.get(), error: String(e) });
        },
      )
      .finally(() => {
        if (this.newest === request) this.newest = null;
      });
    this.newest = request;
    return request;
  };

  /** For a write: loads the list again when it has ended, also when it failed halfway. */
  readonly reloadAfter = async <R>(write: Promise<R>): Promise<R> => {
    try {
      return await write;
    } finally {
      await this.reload();
    }
  };

  /** The same content keeps the same array, so that effects which depend on it do not run again. */
  private show(items: T[]) {
    const { items: before, loaded, error } = this.state.get();
    const same = JSON.stringify(before) === JSON.stringify(items);
    if (same && loaded && error === null) return;
    this.state.set({ items: same ? before : items, loaded: true, error: null });
  }
}

export function useCachedList<T>(list: CachedList<T>): State<T> {
  useEffect(() => {
    list.ensure();
  }, [list]);
  return useStore(list.state);
}
