import { IBackend, Injectable } from "@/di";
import type { CreateCronJob, CronJob, UpdateCronJob } from "@/types";

/** Cron jobs of a server. */
@Injectable([IBackend])
export class CronService {
  constructor(private readonly backend: IBackend) {}

  readonly listCronJobs = (serverId: string) => this.backend.call<CronJob[]>("list_cronjobs", { serverId });
  readonly addCronJob = (serverId: string, data: CreateCronJob) => this.backend.call<CronJob[]>("add_cronjob", { serverId, data });
  readonly updateCronJob = (serverId: string, data: UpdateCronJob) => this.backend.call<CronJob[]>("update_cronjob", { serverId, data });
  readonly deleteCronJob = (serverId: string, id: number) => this.backend.call<CronJob[]>("delete_cronjob", { serverId, id });
  readonly toggleCronJob = (serverId: string, id: number) => this.backend.call<CronJob[]>("toggle_cronjob", { serverId, id });
}
