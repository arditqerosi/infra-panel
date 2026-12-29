import { useEffect } from "react";
import { useService } from "@/di";
import { PackagesService } from "@/services/packages.service";
import { Select } from "@/components/Select";
import { Notice } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import { sourceTrouble } from "@/lib/packageNews";
import { useLoad } from "@/pages/cluster/config/useLoad";
import type { ChartSource, ChartVersion, HelmSource } from "@/types";

interface Props {
  sources: ChartSource[];
  value: HelmSource;
  onChange: (value: HelmSource) => void;
}

/** Chooses a source and one of its charts. */
export function ChartPicker({ sources, value, onChange }: Props) {
  const source = sources.find((one) => one.address === value.source);
  const chart = source?.charts.find((one) => one.name === value.chart);
  const trouble = source && sourceTrouble(source);

  function chooseSource(address: string) {
    const charts = sources.find((one) => one.address === address)?.charts ?? [];
    onChange({ source: address, chart: charts.length === 1 ? charts[0].name : "" });
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap gap-4">
        <Select
          className="flex-1 min-w-64"
          label="Source"
          value={value.source}
          onChange={chooseSource}
          options={sources.map((one) => ({ value: one.address, label: one.address }))}
        />
        <Select
          className="flex-1 min-w-64"
          label="Chart"
          value={value.chart}
          onChange={(name) => onChange({ ...value, chart: name })}
          options={(source?.charts ?? []).map((one) => ({ value: one.name, label: one.deprecated ? `${one.name} (given up)` : one.name }))}
        />
      </div>
      {chart?.about && <p className="text-sm text-muted">{chart.about}</p>}
      {chart?.deprecated && <Notice kind="warning">Its maker gave this chart up: nobody fixes problems in it any more.</Notice>}
      {trouble && <Notice kind="warning">{trouble}</Notice>}
    </div>
  );
}

function label(one: ChartVersion): string {
  const program =
    one.app_version && one.app_version.replace(/^v/, "") !== one.version.replace(/^v/, "") ? `, program ${one.app_version}` : "";
  return `${one.version}${program}${one.created ? `, ${formatTime(one.created)}` : ""}`;
}

interface VersionProps {
  source: HelmSource;
  value: string;
  /** Marked in the list. */
  installed?: string;
  onChange: (version: string) => void;
}

/** The versions of a chart, newest first. Chooses the newest when none is chosen. */
export function VersionPicker({ source, value, installed, onChange }: VersionProps) {
  const packagesService = useService(PackagesService);
  const { data, error } = useLoad<ChartVersion[]>(() => packagesService.chartVersions(source), [source.source, source.chart]);
  useEffect(() => {
    if (data && !data.some((one) => one.version === value)) onChange(data[0]?.version ?? "");
  }, [data]);
  if (error) return <Notice kind="error">{error}</Notice>;
  return (
    <Select
      className="max-w-xl"
      label="Version"
      value={value}
      onChange={onChange}
      placeholder={data ? "Choose…" : "Loading…"}
      options={(data ?? []).map((one) => ({
        value: one.version,
        label: one.version === installed ? `${label(one)} (installed)` : label(one),
      }))}
    />
  );
}
