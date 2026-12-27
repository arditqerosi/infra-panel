import { ReactNode, useEffect, useRef, useState } from "react";
import { IBackend, useService } from "@/di";
import { SessionService } from "@/services/session.service";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Notice, SectionTitle, td } from "@/components/infra/bits";
import type { ImageScan } from "@/types";

const SHOWN = 50;

function count(scan: ImageScan, severity: string): number {
  return scan.vulnerabilities.filter((found) => found.severity === severity).length;
}

function ScanResult({ scan }: { scan: ImageScan }) {
  const [onlyFixable, setOnlyFixable] = useState(true);
  if (scan.error) {
    return (
      <Notice kind="error">
        {scan.image && `${scan.image}: `}
        {scan.error}
      </Notice>
    );
  }
  const critical = count(scan, "CRITICAL");
  const high = count(scan, "HIGH");
  const fixable = scan.vulnerabilities.filter((found) => found.fixed);
  const shown = onlyFixable ? fixable : scan.vulnerabilities;
  return (
    <details className="border-t border-line pt-3">
      <summary className="cursor-pointer text-sm text-ink">
        <span className="font-mono text-xs font-semibold">{scan.image}</span>{" "}
        {critical + high === 0 ? (
          <span className="text-fineink">nothing serious known</span>
        ) : (
          <span>
            <span className={critical ? "font-semibold text-badink" : "text-muted"}>{critical} critical</span>, {high} high,{" "}
            {fixable.length} with a fix
          </span>
        )}
      </summary>
      {critical + high > 0 && (
        <div className="mt-2 overflow-x-auto">
          <Button size="sm" variant="secondary" active={onlyFixable} aria-pressed={onlyFixable} onClick={() => setOnlyFixable(!onlyFixable)}>
            Only with a fix
          </Button>
          <table className="mt-2 w-full">
            <tbody>
              {shown.slice(0, SHOWN).map((found) => (
                <tr key={`${found.id} ${found.package} ${found.installed}`} className="border-t border-line">
                  <td className={`${td} whitespace-nowrap font-mono text-xs ${found.severity === "CRITICAL" ? "font-semibold text-badink" : ""}`}>{found.id}</td>
                  <td className={td}>
                    {found.package} {found.installed}
                  </td>
                  <td className={td}>{found.fixed ? `fixed in ${found.fixed}` : <span className="text-muted">no fix yet</span>}</td>
                  <td className={`${td} text-muted`}>{found.title}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {shown.length > SHOWN && <p className="mt-2 px-3 text-xs text-muted">The {SHOWN} most serious of {shown.length}.</p>}
        </div>
      )}
    </details>
  );
}

/** Known vulnerabilities in the images of the running containers. */
export function ImageScanCard({
  scan: run,
  where,
  empty,
  children,
}: {
  scan: (session: string) => Promise<ImageScan[]>;
  /** Where the scanner runs, and for which images. */
  where: string;
  /** Said when there is no image. */
  empty: string;
  children?: ReactNode;
}) {
  const backend = useService(IBackend);
  const sessionService = useService(SessionService);
  const [scans, setScans] = useState<ImageScan[] | null>(null);
  const [step, setStep] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const session = useRef<string | null>(null);

  useEffect(
    () => () => {
      if (session.current) sessionService.logsStop(session.current).catch(() => {});
    },
    [],
  );

  async function scan() {
    const id = crypto.randomUUID();
    session.current = id;
    setError(null);
    setScans(null);
    setStep("Downloading the scanner");
    const stop = await backend.listen<string>(`scan-${id}`, (event) => setStep(event.payload));
    try {
      setScans(await run(id));
    } catch (e) {
      setError(String(e));
    } finally {
      stop();
      session.current = null;
      setStep(null);
    }
  }

  return (
    <Card className="p-5">
      <SectionTitle
        right={
          step ? (
            <Button size="sm" variant="danger" onClick={() => session.current && sessionService.logsStop(session.current)}>
              Stop
            </Button>
          ) : (
            <Button size="sm" onClick={scan}>
              Scan images
            </Button>
          )
        }
      >
        Known vulnerabilities in images
      </SectionTitle>
      <p className="mb-3 text-sm text-muted">
        Runs the free scanner Trivy in a container {where}. It takes some
        minutes, processor time and about 3 GB of disk, and removes the scanner and its data again at the end.
      </p>
      {children}
      <div className="flex flex-col gap-3">
        {step && <Notice>{step}…</Notice>}
        {error && <Notice kind="error">{error}</Notice>}
        {scans?.length === 0 && <p className="text-sm text-muted">{empty}</p>}
        {scans?.map((result, index) => <ScanResult key={index} scan={result} />)}
      </div>
    </Card>
  );
}
