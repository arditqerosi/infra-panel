import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CronJob } from "@/types";
import { Button, Card, Spinner } from "@/components";

interface Props {
  serverId: string;
}

const EMPTY_FORM = { schedule: "", command: "" };

function cronHint(schedule: string): string {
  const parts = schedule.trim().split(/\s+/);
  if (parts.length !== 5) return "";
  const [min, hour, dom, mon, dow] = parts;
  if (schedule === "* * * * *") return "Every minute";
  if (min === "0" && hour === "*") return "Every hour";
  if (min !== "*" && hour !== "*" && dom === "*" && mon === "*" && dow === "*")
    return `Daily at ${hour.padStart(2, "0")}:${min.padStart(2, "0")}`;
  if (dom === "*" && mon === "*" && dow === "0") return "Every Sunday";
  if (dom === "1" && mon === "*" && dow === "*") return "1st of every month";
  if (min.startsWith("*/")) return `Every ${min.slice(2)} minutes`;
  return "";
}

export function CronJobsPanel({ serverId }: Props) {
  const [jobs, setJobs] = useState<CronJob[]>([]);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState<number | "new" | null>(null);
  const [editId, setEditId] = useState<number | null>(null);
  const [editForm, setEditForm] = useState(EMPTY_FORM);
  const [newForm, setNewForm] = useState(EMPTY_FORM);
  const [showAdd, setShowAdd] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    load();
  }, [serverId]);

  async function load() {
    setLoading(true);
    setError(null);
    try {
      const result = await invoke<CronJob[]>("list_cronjobs", { serverId });
      setJobs(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  async function handleAdd() {
    if (!newForm.schedule.trim() || !newForm.command.trim()) return;
    setSaving("new");
    try {
      const result = await invoke<CronJob[]>("add_cronjob", {
        serverId,
        data: { schedule: newForm.schedule.trim(), command: newForm.command.trim() },
      });
      setJobs(result);
      setNewForm(EMPTY_FORM);
      setShowAdd(false);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(null);
    }
  }

  async function handleUpdate(id: number) {
    if (!editForm.schedule.trim() || !editForm.command.trim()) return;
    setSaving(id);
    try {
      const result = await invoke<CronJob[]>("update_cronjob", {
        serverId,
        data: { id, schedule: editForm.schedule.trim(), command: editForm.command.trim() },
      });
      setJobs(result);
      setEditId(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(null);
    }
  }

  async function handleDelete(id: number) {
    setSaving(id);
    try {
      const result = await invoke<CronJob[]>("delete_cronjob", { serverId, id });
      setJobs(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(null);
    }
  }

  async function handleToggle(id: number) {
    setSaving(id);
    try {
      const result = await invoke<CronJob[]>("toggle_cronjob", { serverId, id });
      setJobs(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(null);
    }
  }

  function startEdit(job: CronJob) {
    setEditId(job.id);
    setEditForm({ schedule: job.schedule, command: job.command });
  }

  return (
    <div>
      <div className="flex items-center justify-between mb-4">
        <h3 className="text-lg font-semibold text-gray-800 dark:text-white">Cron Jobs</h3>
        <div className="flex gap-2">
          <Button variant="secondary" size="sm" onClick={load}>
            Refresh
          </Button>
          <Button size="sm" onClick={() => setShowAdd(true)}>
            + Add Job
          </Button>
        </div>
      </div>

      {error && (
        <div className="mb-4 p-3 rounded-lg bg-red-50 dark:bg-red-900/20 text-red-600 dark:text-red-400 text-sm font-mono">
          {error}
        </div>
      )}

      {loading ? (
        <Card className="p-8 text-center">
          <Spinner size="lg" />
        </Card>
      ) : (
        <>
          {showAdd && (
            <Card className="p-4 mb-3">
              <p className="text-xs font-semibold text-gray-500 dark:text-gray-400 uppercase tracking-wide mb-3">
                New Cron Job
              </p>
              <div className="flex flex-col gap-2">
                <div className="flex gap-2">
                  <div className="w-48">
                    <input
                      className="w-full px-3 py-2 text-sm rounded-lg border border-gray-200 dark:border-gray-700 bg-white dark:bg-gray-800 text-gray-800 dark:text-white font-mono focus:outline-none focus:ring-2 focus:ring-indigo-500"
                      placeholder="*/5 * * * *"
                      value={newForm.schedule}
                      onChange={(e) => setNewForm({ ...newForm, schedule: e.target.value })}
                    />
                    {newForm.schedule && (
                      <p className="mt-1 text-xs text-indigo-500 dark:text-indigo-400 font-medium">
                        {cronHint(newForm.schedule) || ""}
                      </p>
                    )}
                  </div>
                  <input
                    className="flex-1 px-3 py-2 text-sm rounded-lg border border-gray-200 dark:border-gray-700 bg-white dark:bg-gray-800 text-gray-800 dark:text-white font-mono focus:outline-none focus:ring-2 focus:ring-indigo-500"
                    placeholder="/path/to/script.sh >> /var/log/job.log 2>&1"
                    value={newForm.command}
                    onChange={(e) => setNewForm({ ...newForm, command: e.target.value })}
                  />
                </div>
                <div className="flex gap-2 justify-end">
                  <Button variant="secondary" size="sm" onClick={() => { setShowAdd(false); setNewForm(EMPTY_FORM); }}>
                    Cancel
                  </Button>
                  <Button size="sm" loading={saving === "new"} onClick={handleAdd}>
                    Save
                  </Button>
                </div>
              </div>
            </Card>
          )}

          {jobs.length === 0 && !showAdd ? (
            <Card className="p-8 text-center">
              <p className="text-gray-500 dark:text-gray-400 mb-4 text-sm">No cron jobs found</p>
              <Button size="sm" onClick={() => setShowAdd(true)}>
                + Add First Job
              </Button>
            </Card>
          ) : (
            <div className="space-y-2">
              {jobs.map((job) => (
                <Card key={job.id} className={`p-4 transition-opacity ${!job.enabled ? "opacity-50" : ""}`}>
                  {editId === job.id ? (
                    <div className="flex flex-col gap-2">
                      <div className="flex gap-2">
                        <div className="w-48">
                          <input
                            className="w-full px-3 py-2 text-sm rounded-lg border border-gray-200 dark:border-gray-700 bg-white dark:bg-gray-800 text-gray-800 dark:text-white font-mono focus:outline-none focus:ring-2 focus:ring-indigo-500"
                            value={editForm.schedule}
                            onChange={(e) => setEditForm({ ...editForm, schedule: e.target.value })}
                          />
                          {editForm.schedule && (
                            <p className="mt-1 text-xs text-indigo-500 dark:text-indigo-400 font-medium">
                              {cronHint(editForm.schedule) || ""}
                            </p>
                          )}
                        </div>
                        <input
                          className="flex-1 px-3 py-2 text-sm rounded-lg border border-gray-200 dark:border-gray-700 bg-white dark:bg-gray-800 text-gray-800 dark:text-white font-mono focus:outline-none focus:ring-2 focus:ring-indigo-500"
                          value={editForm.command}
                          onChange={(e) => setEditForm({ ...editForm, command: e.target.value })}
                        />
                      </div>
                      <div className="flex gap-2 justify-end">
                        <Button variant="secondary" size="sm" onClick={() => setEditId(null)}>
                          Cancel
                        </Button>
                        <Button size="sm" loading={saving === job.id} onClick={() => handleUpdate(job.id)}>
                          Save
                        </Button>
                      </div>
                    </div>
                  ) : (
                    <div className="flex items-center gap-3">
                      <div
                        role="switch"
                        aria-checked={job.enabled}
                        onClick={() => saving !== job.id && handleToggle(job.id)}
                        className={`w-10 h-5 rounded-full transition-colors flex-shrink-0 cursor-pointer select-none ${
                          saving === job.id ? "opacity-50 pointer-events-none" : ""
                        } ${job.enabled ? "bg-emerald-500" : "bg-gray-300 dark:bg-gray-600"}`}
                        title={job.enabled ? "Disable" : "Enable"}
                      >
                        <span
                          className={`block w-4 h-4 mt-0.5 mx-0.5 rounded-full bg-white shadow transition-transform ${
                            job.enabled ? "translate-x-5" : "translate-x-0"
                          }`}
                        />
                      </div>

                      <code className="text-xs font-mono text-indigo-600 dark:text-indigo-400 bg-indigo-50 dark:bg-indigo-900/20 px-2 py-1 rounded flex-shrink-0">
                        {job.schedule}
                      </code>

                      <div className="flex-1 min-w-0">
                        <p className="text-sm font-mono text-gray-700 dark:text-gray-300 truncate">
                          {job.command}
                        </p>
                        {cronHint(job.schedule) && (
                          <p className="text-xs text-gray-400 dark:text-gray-500 mt-0.5">
                            {cronHint(job.schedule)}
                          </p>
                        )}
                      </div>

                      <div className="flex gap-1.5 flex-shrink-0">
                        <Button variant="secondary" size="sm" onClick={() => startEdit(job)}>
                          Edit
                        </Button>
                        <Button
                          variant="danger"
                          size="sm"
                          loading={saving === job.id}
                          onClick={() => handleDelete(job.id)}
                        >
                          Delete
                        </Button>
                      </div>
                    </div>
                  )}
                </Card>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}
