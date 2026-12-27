import { IBackend, Injectable } from "@/di";
import type { Alert, ErrorPage, Limits, LimitsOwner, LogHits, Series } from "@/types";

/** Measured values, alerts, errors and the limits that send a notification. */
@Injectable([IBackend])
export class MonitoringService {
  constructor(private readonly backend: IBackend) {}

  readonly prometheusRange = (clusterId: string, query: string, minutes: number) =>
    this.backend.call<Series[]>("prometheus_range", { clusterId, query, minutes });
  readonly listAlerts = (clusterId: string) => this.backend.call<Alert[]>("list_alerts", { clusterId });
  readonly silenceAlert = (clusterId: string, labels: Record<string, string>, minutes: number, comment: string) =>
    this.backend.call<string>("silence_alert", { clusterId, labels, minutes, comment });
  readonly setErrorsToken = (clusterId: string, token: string) =>
    this.backend.call<void>("set_errors_token", { clusterId, token });
  readonly hasErrorsToken = (clusterId: string) => this.backend.call<boolean>("has_errors_token", { clusterId });
  readonly listErrors = (clusterId: string, cursor: string | undefined, search: string) =>
    this.backend.call<ErrorPage>("list_errors", { clusterId, cursor, search });
  readonly limits = (owner: LimitsOwner, id: string) => this.backend.call<Limits>("get_limits", { owner, id });
  readonly setLimits = (owner: LimitsOwner, id: string, limits: Limits) => this.backend.call<void>("set_limits", { owner, id, limits });
  readonly searchLogs = (serverId: string, text: string, minutes: number) =>
    this.backend.call<LogHits>("search_logs", { serverId, text, minutes });
}
