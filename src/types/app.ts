export interface LockState {
  /** This computer can ask who it is. */
  available: boolean;
  /** null = the lock is off */
  minutes: number | null;
  locked: boolean;
}

export interface AppUpdate {
  version: string;
  notes: string | null;
}

export interface ImportResult {
  added: number;
  skipped: number;
  auto_deploy_off: string[];
  errors: string[];
}
