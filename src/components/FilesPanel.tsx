import { useState } from "react";
import { useService } from "@/di";
import { FileService } from "@/services/file.service";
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

/** The server's files over SFTP: look around, edit a text file, download, upload, rename, delete. */
export function FilesPanel({ serverId }: { serverId: string }) {
  const fileService = useService(FileService);
  const [folder, setFolder] = useState<RemoteFolder | null>(null);
  const [path, setPath] = useState("");
  const [file, setFile] = useState<OpenFile | null>(null);
  const [replace, setReplace] = useState(false);
  const [naming, setNaming] = useState<{ entry: FileEntry | null; name: string } | null>(null);
  const [deleting, setDeleting] = useState<FileEntry | null>(null);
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
    const next = await fileService.listFiles(serverId, target);
    setFolder(next);
    setPath(next.path);
    pages.setSearch("");
  }

  function open(entry: FileEntry) {
    run(async () => {
      if (entry.is_dir) return show(entry.path);
      const text = await fileService.readTextFile(serverId, entry.path);
      setFile({ path: entry.path, original: text, text });
    });
  }

  function save(current: OpenFile) {
    run(async () => {
      await fileService.writeTextFile(serverId, current.path, current.original, current.text);
      setFile(null);
      await show(parent(current.path));
      setDone(`Saved ${current.path}`);
    });
  }

  /** Makes a folder, or renames the entry the dialog was opened for. */
  function saveName(current: { entry: FileEntry | null; name: string }, inFolder: string) {
    run(async () => {
      if (current.entry) await fileService.renameFile(serverId, current.entry.path, current.name);
      else await fileService.createFolder(serverId, inFolder, current.name);
      setNaming(null);
      await show(inFolder);
      setDone(current.entry ? `Renamed ${current.entry.name} to ${current.name}` : `Created ${current.name}`);
    });
  }

  if (!folder) {
    return (
      <div>
        <h3 className="text-lg font-semibold text-ink mb-4">Files</h3>
        <Card className="p-8 text-center">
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
      <h3 className="text-lg font-semibold text-ink mb-4">Files</h3>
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
        <Button variant="secondary" disabled={busy} onClick={() => setNaming({ entry: null, name: "" })}>
          New folder
        </Button>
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
              const name = await fileService.uploadFile(serverId, folder.path, replace);
              if (!name) return;
              await show(folder.path);
              setDone(`Uploaded ${name}`);
            })
          }
        >
          Upload
        </Button>
      </form>
      {error && !file && !naming && <Notice kind="error">{error}</Notice>}
      {done && <Notice>{done}</Notice>}
      <Card className="mt-3 overflow-x-auto">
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
              <tr key={entry.path} className="border-t border-line">
                <td className={td}>
                  <Button variant="plain" className="font-mono text-left hover:underline" disabled={busy} onClick={() => open(entry)}>
                    {entry.is_dir ? `${entry.name}/` : entry.name}
                  </Button>
                </td>
                <td className={td}>{entry.is_dir ? "" : formatBytes(entry.size)}</td>
                <td className={td}>{entry.modified ? formatTime(new Date(entry.modified * 1000).toISOString()) : "–"}</td>
                <td className={`${td} font-mono text-xs`}>{entry.permissions?.toString(8).padStart(3, "0") ?? "–"}</td>
                <td className={`${td} text-right`}>
                  <div className="flex flex-wrap justify-end gap-1.5">
                    {!entry.is_dir && (
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={busy}
                        onClick={() =>
                          run(async () => {
                            if (await fileService.downloadFile(serverId, entry.path)) setDone(`Downloaded ${entry.name}`);
                          })
                        }
                      >
                        Download
                      </Button>
                    )}
                    <Button size="sm" variant="secondary" disabled={busy} onClick={() => setNaming({ entry, name: entry.name })}>
                      Rename
                    </Button>
                    <Button size="sm" variant="danger" disabled={busy} onClick={() => setDeleting(entry)}>
                      Delete
                    </Button>
                  </div>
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
      {naming && (
        <Modal
          title={naming.entry ? `Rename ${naming.entry.name}` : "New folder"}
          onClose={() => {
            setNaming(null);
            setError(null);
          }}
        >
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              saveName(naming, folder.path);
            }}
          >
            {error && <Notice kind="error">{error}</Notice>}
            <TextField label="Name" mono required value={naming.name} onChange={(name) => setNaming({ ...naming, name })} />
            <Button type="submit" className="self-end" loading={busy} disabled={!naming.name.trim() || naming.name === naming.entry?.name}>
              {naming.entry ? "Rename" : "Create"}
            </Button>
          </form>
        </Modal>
      )}
      <ConfirmModal
        open={!!deleting}
        danger
        title={`Delete ${deleting?.name}?`}
        message={`${deleting?.path} is deleted on the server. This cannot be undone.${deleting?.is_dir ? " Only an empty folder can be deleted." : ""}`}
        confirmText="Delete"
        onConfirm={() => {
          const entry = deleting;
          setDeleting(null);
          if (!entry) return;
          run(async () => {
            await fileService.deleteFile(serverId, entry.path);
            await show(folder.path);
            setDone(`Deleted ${entry.name}`);
          });
        }}
        onCancel={() => setDeleting(null)}
      />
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
