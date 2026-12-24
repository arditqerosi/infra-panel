import { useState } from "react";
import { api } from "@/api";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { CodeArea } from "@/components/CodeArea";
import { ConfirmModal } from "@/components/ConfirmModal";
import { Pagination } from "@/components/Pagination";
import { SearchInput } from "@/components/SearchInput";
import { TextField } from "@/components/TextField";
import { Modal } from "@/components/infra/Modal";
import { Notice, td, th } from "@/components/infra/bits";
import { formatBytes, formatTime } from "@/lib/format";
import { usePaged } from "@/lib/usePaged";
import type { FileEntry, RemoteFolder } from "@/types";

interface OpenFile {
  path: string;
  original: string;
  text: string;
}

function parent(path: string): string {
  return path.slice(0, path.lastIndexOf("/")) || "/";
}

/** The server's files over SFTP: look around, edit a text file, download, upload. */
export function FilesPanel({ serverId }: { serverId: string }) {
  const [folder, setFolder] = useState<RemoteFolder | null>(null);
  const [path, setPath] = useState("");
  const [file, setFile] = useState<OpenFile | null>(null);
  const [replace, setReplace] = useState(false);
  const [discarding, setDiscarding] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const pages = usePaged(folder?.entries ?? []);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      await action();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function show(target: string) {
    const next = await api.listFiles(serverId, target);
    setFolder(next);
    setPath(next.path);
    pages.setSearch("");
  }

  function open(entry: FileEntry) {
    run(async () => {
      if (entry.is_dir) return show(entry.path);
      const text = await api.readTextFile(serverId, entry.path);
      setFile({ path: entry.path, original: text, text });
    });
  }

  function save(current: OpenFile) {
    run(async () => {
      await api.writeTextFile(serverId, current.path, current.original, current.text);
      setFile(null);
      await show(parent(current.path));
      setDone(`Saved ${current.path}`);
    });
  }

  if (!folder) {
    return (
      <div>
        <h3 className="text-lg font-semibold text-gray-800 dark:text-white mb-4">Files</h3>
        <Card className="p-8 text-center hover:!transform-none">
          {error && <Notice kind="error">{error}</Notice>}
          <Button loading={busy} className="mt-2" onClick={() => run(() => show(""))}>
            Browse files
          </Button>
        </Card>
      </div>
    );
  }

  return (
    <div>
      <h3 className="text-lg font-semibold text-gray-800 dark:text-white mb-4">Files</h3>
      <form
        className="flex flex-wrap items-center gap-2 mb-3"
        onSubmit={(event) => {
          event.preventDefault();
          run(() => show(path));
        }}
      >
        <Button variant="secondary" disabled={folder.path === "/" || busy} onClick={() => run(() => show(parent(folder.path)))}>
          ↑ Up
        </Button>
        <TextField mono className="flex-1 min-w-64" value={path} onChange={setPath} />
        <Button type="submit" variant="secondary" loading={busy}>
          Go
        </Button>
        <SearchInput className="w-44" placeholder="Filter" value={pages.search} onChange={pages.setSearch} />
        <Button
          variant="secondary"
          active={replace}
          title="An upload may overwrite a file with the same name"
          onClick={() => setReplace(!replace)}
        >
          Replace existing
        </Button>
        <Button
          disabled={busy}
          onClick={() =>
            run(async () => {
              const name = await api.uploadFile(serverId, folder.path, replace);
              if (!name) return;
              await show(folder.path);
              setDone(`Uploaded ${name}`);
            })
          }
        >
          Upload
        </Button>
      </form>
      {error && !file && <Notice kind="error">{error}</Notice>}
      {done && <Notice>{done}</Notice>}
      <Card className="mt-3 overflow-x-auto hover:!transform-none">
        <table className="w-full">
          <thead>
            <tr>
              <th className={th}>Name</th>
              <th className={th}>Size</th>
              <th className={th}>Changed</th>
              <th className={th}>Mode</th>
              <th className={th} />
            </tr>
          </thead>
          <tbody>
            {pages.shown.map((entry) => (
              <tr key={entry.path} className="border-t border-white/10">
                <td className={td}>
                  <Button variant="plain" className="font-mono text-left hover:underline" disabled={busy} onClick={() => open(entry)}>
                    {entry.is_dir ? `${entry.name}/` : entry.name}
                  </Button>
                </td>
                <td className={td}>{entry.is_dir ? "" : formatBytes(entry.size)}</td>
                <td className={td}>{entry.modified ? formatTime(new Date(entry.modified * 1000).toISOString()) : "–"}</td>
                <td className={`${td} font-mono text-xs`}>{entry.permissions?.toString(8).padStart(3, "0") ?? "–"}</td>
                <td className={`${td} text-right`}>
                  {!entry.is_dir && (
                    <Button
                      size="sm"
                      variant="secondary"
                      disabled={busy}
                      onClick={() =>
                        run(async () => {
                          if (await api.downloadFile(serverId, entry.path)) setDone(`Downloaded ${entry.name}`);
                        })
                      }
                    >
                      Download
                    </Button>
                  )}
                </td>
              </tr>
            ))}
            {folder.entries.length === 0 && (
              <tr>
                <td className={td} colSpan={5}>
                  This folder is empty.
                </td>
              </tr>
            )}
          </tbody>
        </table>
        <div className="px-4 pb-3">
          <Pagination {...pages.pager} />
        </div>
      </Card>

      {file && (
        <Modal
          title={file.path}
          wide
          onClose={() => (file.text === file.original ? setFile(null) : setDiscarding(true))}
        >
          <div className="flex flex-col gap-3">
            {error && <Notice kind="error">{error}</Notice>}
            <CodeArea className="h-[60vh]" value={file.text} onChange={(text) => setFile({ ...file, text })} />
            <Button className="self-start" loading={busy} disabled={file.text === file.original} onClick={() => save(file)}>
              Save on the server
            </Button>
          </div>
        </Modal>
      )}
      <ConfirmModal
        open={discarding}
        danger
        title="Discard the changes?"
        message="This file has changes that are not saved."
        confirmText="Discard"
        onConfirm={() => {
          setDiscarding(false);
          setFile(null);
          setError(null);
        }}
        onCancel={() => setDiscarding(false)}
      />
    </div>
  );
}
