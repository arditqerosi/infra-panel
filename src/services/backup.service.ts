import { IBackend, Injectable } from "@/di";
import type { BackupList, ClusterBackupSettings, ClusterBackups, VolumeBackup } from "@/types";

/** Backups of databases, of a project or a cluster. */
@Injectable([IBackend])
export class BackupService {
  constructor(private readonly backend: IBackend) {}

  readonly listBackups = (projectId: string) => this.backend.call<BackupList>("list_backups", { projectId });
  /** Returns how many databases were backed up. */
  readonly backupNow = (projectId: string) => this.backend.call<number>("backup_now", { projectId });
  /** Returns the backup that was made of the database just before. */
  readonly restoreBackup = (projectId: string, service: string, database: string, file: string) =>
    this.backend.call<string>("restore_backup", { projectId, service, database, file });
  readonly deleteBackup = (projectId: string, service: string, database: string, file: string) =>
    this.backend.call<void>("delete_backup", { projectId, service, database, file });
  readonly listClusterBackups = (clusterId: string) => this.backend.call<ClusterBackups>("list_cluster_backups", { clusterId });
  /** Returns how many databases were backed up. */
  readonly backupClusterNow = (clusterId: string) => this.backend.call<number>("backup_cluster_now", { clusterId });
  /** Only the databases on these volumes. `claims`: `namespace/name`. */
  readonly backupVolumes = (clusterId: string, claims: string[]) => this.backend.call<VolumeBackup[]>("backup_volumes", { clusterId, claims });
  /** Returns the backup that was made of the database just before. */
  readonly restoreClusterBackup = (clusterId: string, service: string, database: string, file: string) =>
    this.backend.call<string>("restore_cluster_backup", { clusterId, service, database, file });
  readonly deleteClusterBackup = (clusterId: string, service: string, database: string, file: string) =>
    this.backend.call<void>("delete_cluster_backup", { clusterId, service, database, file });
  readonly setClusterBackupSettings = (clusterId: string, settings: ClusterBackupSettings) =>
    this.backend.call<void>("set_cluster_backup_settings", { clusterId, settings });
  readonly openBackupFolder = () => this.backend.call<void>("open_backup_folder");
}
