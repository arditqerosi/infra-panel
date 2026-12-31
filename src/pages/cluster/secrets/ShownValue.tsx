import { useEffect, useState } from "react";
import { useService } from "@/di";
import { EnvFilesService } from "@/services/env-files.service";
import { Button } from "@/components";
import { CopyButton } from "@/components/CopyButton";
import { useAction } from "@/lib/useAction";
import type { EnvFile } from "@/types";

const SHOWN_FOR = 30_000;

/** One value after a click. It leaves the screen by itself, and when its file changes. */
export function ShownValue({ clusterId, file, name }: { clusterId: string; file: EnvFile; name: string }) {
  const envFilesService = useService(EnvFilesService);
  const { busy, error, run } = useAction();
  const [value, setValue] = useState<string | null>(null);

  useEffect(() => {
    if (value === null) return;
    const timer = window.setTimeout(() => setValue(null), SHOWN_FOR);
    return () => window.clearTimeout(timer);
  }, [value]);
  useEffect(() => setValue(null), [file.mark]);

  if (value === null) {
    return (
      <>
        {error && <span className="max-w-md text-xs text-badink">{error}</span>}
        <Button size="sm" variant="secondary" loading={busy} onClick={() => run(async () => setValue(await envFilesService.show(clusterId, file.name, name)))}>
          Show
        </Button>
      </>
    );
  }
  return (
    <>
      <code className="max-w-xs whitespace-pre-wrap break-all rounded-xl bg-well px-3 py-1.5 text-xs text-ink">{value}</code>
      <CopyButton text={value} />
      <Button size="sm" variant="secondary" onClick={() => setValue(null)}>
        Hide
      </Button>
    </>
  );
}
