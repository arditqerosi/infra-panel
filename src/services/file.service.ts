import { IBackend, Injectable } from "@/di";
import type { RemoteFolder } from "@/types";

/** Files on a server. */
@Injectable([IBackend])
export class FileService {
  constructor(private readonly backend: IBackend) {}

  readonly listFiles = (serverId: string, path: string) => this.backend.call<RemoteFolder>("list_files", { serverId, path });
  readonly readTextFile = (serverId: string, path: string) => this.backend.call<string>("read_text_file", { serverId, path });
  readonly writeTextFile = (serverId: string, path: string, original: string, contents: string) =>
    this.backend.call<void>("write_text_file", { serverId, path, original, contents });
  readonly downloadFile = (serverId: string, path: string) => this.backend.call<boolean>("download_file", { serverId, path });
  readonly uploadFile = (serverId: string, folder: string, overwrite: boolean) =>
    this.backend.call<string | null>("upload_file", { serverId, folder, overwrite });
  readonly createFolder = (serverId: string, folder: string, name: string) =>
    this.backend.call<void>("create_folder", { serverId, folder, name });
  readonly renameFile = (serverId: string, path: string, name: string) =>
    this.backend.call<void>("rename_file", { serverId, path, name });
  /** A file or an empty folder. */
  readonly deleteFile = (serverId: string, path: string) => this.backend.call<void>("delete_file", { serverId, path });
}
