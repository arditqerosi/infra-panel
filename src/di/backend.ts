import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** The Rust side. Services only know this, so a test can put something else in its place. */
export abstract class IBackend {
  abstract call<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** Resolves to the function that stops listening. */
  abstract listen<T>(event: string, onEvent: (event: { payload: T }) => void): Promise<() => void>;
}

export class TauriBackend extends IBackend {
  call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    return invoke<T>(command, args);
  }

  listen<T>(event: string, onEvent: (event: { payload: T }) => void): Promise<() => void> {
    return listen<T>(event, onEvent);
  }
}
