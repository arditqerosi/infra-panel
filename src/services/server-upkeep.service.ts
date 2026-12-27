import { IBackend, Injectable } from "@/di";
import type { ImageCleanUp, ImageScan, ImageSpace, RestartPlan, RestartRun, SecurityFinding, SignInKey, SignIns, UpdatesPlan, UpdatesRun } from "@/types";

/** Looking after a server: images, updates, restarts and who signs in. */
@Injectable([IBackend])
export class ServerUpkeepService {
  constructor(private readonly backend: IBackend) {}

  readonly imageSpace = (serverId: string) => this.backend.call<ImageSpace>("image_space", { serverId });
  /** Returns how much space it freed. */
  readonly cleanImages = (serverId: string, what: ImageCleanUp) => this.backend.call<string>("clean_images", { serverId, what });
  /** The image it is at arrives as `scan-<sessionId>`; `logsStop` stops it. */
  readonly scanImages = (serverId: string, sessionId: string) => this.backend.call<ImageScan[]>("scan_images", { serverId, sessionId });
  readonly securityCheck = (serverId: string) => this.backend.call<SecurityFinding[]>("security_check", { serverId });
  /** Asks the package sources first, so it takes a while. */
  readonly planUpdates = (serverId: string) => this.backend.call<UpdatesPlan>("plan_updates", { serverId });
  /** Every change of the run arrives as `updates-run`. */
  readonly installUpdates = (serverId: string) => this.backend.call<void>("install_updates", { serverId });
  readonly updatesRun = (serverId: string) => this.backend.call<UpdatesRun | null>("updates_run", { serverId });
  readonly planRestart = (serverId: string) => this.backend.call<RestartPlan>("plan_restart", { serverId });
  /** `name` as the person typed it. Every step arrives as `server-restart`. */
  readonly restartServer = (serverId: string, name: string) => this.backend.call<void>("restart_server", { serverId, name });
  readonly restartRun = (serverId: string) => this.backend.call<RestartRun | null>("restart_run", { serverId });
  readonly listSignIns = (serverId: string) => this.backend.call<SignIns>("list_sign_ins", { serverId });
  readonly listSignInKeys = (serverId: string) => this.backend.call<SignInKey[]>("list_sign_in_keys", { serverId });
  readonly addSignInKey = (serverId: string, key: string) => this.backend.call<void>("add_sign_in_key", { serverId, key });
  readonly deleteSignInKey = (serverId: string, fingerprint: string) =>
    this.backend.call<void>("delete_sign_in_key", { serverId, fingerprint });
}
