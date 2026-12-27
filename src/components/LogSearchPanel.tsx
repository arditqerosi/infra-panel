import { useState, type ReactNode } from "react";
import { Form } from "@/components/Form";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Select } from "@/components/Select";
import { TextField } from "@/components/TextField";
import { Notice, SectionTitle } from "@/components/infra/bits";
import { formatTime } from "@/lib/format";
import type { LogHits } from "@/types";

const TIMES = [
  { value: "60", label: "Last hour" },
  { value: "1440", label: "Last 24 hours" },
  { value: "10080", label: "Last 7 days" },
  { value: "43200", label: "Last 30 days" },
];

interface Props {
  search: (text: string, minutes: number) => Promise<LogHits>;
  /** More choices, next to the time. */
  children?: ReactNode;
}

/** One search through the logs of every container of a server or a cluster. */
export function LogSearchPanel({ search, children }: Props) {
  const [text, setText] = useState("");
  const [minutes, setMinutes] = useState("1440");
  const [found, setFound] = useState<LogHits | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run() {
    setBusy(true);
    setError(null);
    setFound(null);
    try {
      setFound(await search(text, Number(minutes)));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <SectionTitle>Search all logs</SectionTitle>
      <Form
        className="mb-4 flex flex-wrap items-end gap-3"
        onSubmit={() => {
          run();
        }}
      >
        <TextField className="min-w-56 flex-1" label="Text" mono value={text} onChange={setText} placeholder="timeout" required />
        <Select className="w-44" label="Time" value={minutes} onChange={setMinutes} options={TIMES} />
        {children}
        <Button type="submit" loading={busy}>
          Search
        </Button>
      </Form>
      {error && <Notice kind="error">{error}</Notice>}
      {found && (
        <>
          <p className="mb-3 text-sm text-muted">
            {found.hits.length === 0 ? "Nothing found" : found.hits.length === 1 ? "1 line" : `${found.hits.length} lines`} in {found.containers} containers, newest first.
            {found.cut.length > 0 && ` Only the newest 200 of: ${found.cut.join(", ")}.`}
          </p>
          {found.unread.length > 0 && (
            <div className="mb-3">
              <Notice kind="warning">Not read:{"\n"}{found.unread.join("\n")}</Notice>
            </div>
          )}
          {found.hits.length > 0 && (
            <Card className="max-h-[36rem] overflow-auto p-0">
              <table className="w-full font-mono text-xs leading-5">
                <tbody>
                  {found.hits.map((hit, index) => (
                    <tr key={index} className="border-b border-line align-top last:border-0">
                      <td className="whitespace-nowrap px-4 py-1.5 text-muted">{formatTime(hit.at)}</td>
                      <td className="whitespace-nowrap px-2 py-1.5 font-semibold text-server">{hit.container}</td>
                      <td className="w-full whitespace-pre-wrap break-all px-4 py-1.5 text-ink">{hit.line}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </Card>
          )}
        </>
      )}
    </div>
  );
}
