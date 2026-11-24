import { useEffect, useState } from "react";
import { useParams, useLocation, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { DnsRecord } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";
import { SearchInput } from "@/components/SearchInput";

const PAGE_SIZE = 25;

const RECORD_TYPES = ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA", "HTTPS"];

const emptyRecord = (): DnsRecord => ({
  record_type: "A",
  name: "@",
  data: "",
  ttl: 3600,
  priority: undefined,
});

interface EditState {
  record: DnsRecord;
  originalType: string;
  originalName: string;
}

export function DnsDomainPage() {
  const { domain } = useParams<{ domain: string }>();
  const location = useLocation();
  const navigate = useNavigate();
  const providerId = (location.state as { providerId?: string })?.providerId ?? "";

  const [records, setRecords] = useState<DnsRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [showForm, setShowForm] = useState(false);
  const [editState, setEditState] = useState<EditState | null>(null);
  const [form, setForm] = useState<DnsRecord>(emptyRecord());
  const [saving, setSaving] = useState(false);
  const [deletingKey, setDeletingKey] = useState<string | null>(null);

  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);

  const needsPriority = ["MX", "SRV", "HTTPS"].includes(form.record_type);
  // GoDaddy only accepts HTTPS records in AliasMode (priority 0).
  const defaultPriority = form.record_type === "HTTPS" ? 0 : 10;

  const normalizedQuery = query.trim().toLowerCase();
  const filteredRecords = normalizedQuery
    ? records.filter((r) =>
        [r.record_type, r.name, r.data].some((v) => v.toLowerCase().includes(normalizedQuery))
      )
    : records;
  const pageCount = Math.max(1, Math.ceil(filteredRecords.length / PAGE_SIZE));
  const currentPage = Math.min(page, pageCount - 1);
  const pagedRecords = filteredRecords.slice(
    currentPage * PAGE_SIZE,
    (currentPage + 1) * PAGE_SIZE
  );

  useEffect(() => {
    if (!providerId) {
      navigate("/dns");
      return;
    }
    loadRecords();
  }, [domain, providerId]);

  async function loadRecords() {
    setLoading(true);
    setError(null);
    try {
      const list = await invoke<DnsRecord[]>("list_dns_records", {
        providerId,
        domain,
      });
      setRecords(list);
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }

  function openAdd() {
    setEditState(null);
    setForm(emptyRecord());
    setShowForm(true);
  }

  function openEdit(record: DnsRecord) {
    setEditState({
      record,
      originalType: record.record_type,
      originalName: record.name,
    });
    setForm({ ...record });
    setShowForm(true);
  }

  function closeForm() {
    setShowForm(false);
    setEditState(null);
    setForm(emptyRecord());
    setError(null);
  }

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError(null);
    const record: DnsRecord = {
      ...form,
      priority: needsPriority ? form.priority ?? defaultPriority : undefined,
    };
    try {
      if (editState) {
        await invoke("update_dns_record", {
          providerId,
          domain,
          recordType: editState.originalType,
          name: editState.originalName,
          record,
        });
      } else {
        await invoke("add_dns_record", { providerId, domain, record });
      }
      closeForm();
      loadRecords();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  async function handleDelete(record: DnsRecord) {
    const key = `${record.record_type}:${record.name}`;
    setDeletingKey(key);
    setError(null);
    try {
      await invoke("delete_dns_record", {
        providerId,
        domain,
        recordType: record.record_type,
        name: record.name,
      });
      loadRecords();
    } catch (e) {
      setError(String(e));
    } finally {
      setDeletingKey(null);
    }
  }

  return (
    <div className="space-y-6">
      <div className="flex items-center gap-4">
        <Button variant="secondary" size="sm" onClick={() => navigate("/dns")}>
          ← Back
        </Button>
        <div className="flex-1">
          <h2 className="text-2xl font-bold text-gray-900 dark:text-white">{domain}</h2>
          <p className="text-sm text-gray-500 dark:text-gray-400 mt-0.5">DNS Records</p>
        </div>
        <Button onClick={openAdd} variant="primary" size="sm">
          + Add Record
        </Button>
      </div>

      {error && (
        <div className="glass-card border border-red-400 bg-red-500/10 text-red-400 px-4 py-3 rounded-xl text-sm">
          {error}
        </div>
      )}

      {showForm && (
        <Card className="p-6">
          <h3 className="text-lg font-semibold text-gray-900 dark:text-white mb-4">
            {editState ? "Edit Record" : "Add Record"}
          </h3>
          <form onSubmit={handleSave} className="space-y-4">
            <div className="grid grid-cols-2 gap-4">
              <div>
                <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                  Type
                </label>
                <select
                  className="glass-input w-full"
                  value={form.record_type}
                  onChange={(e) => setForm({ ...form, record_type: e.target.value })}
                >
                  {RECORD_TYPES.map((t) => (
                    <option key={t} value={t}>
                      {t}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                  Name
                </label>
                <input
                  className="glass-input w-full font-mono"
                  placeholder="@ or subdomain"
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                  required
                />
              </div>
            </div>
            <div>
              <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                Value
              </label>
              <input
                className="glass-input w-full font-mono"
                placeholder={
                  form.record_type === "A"
                    ? "IP address e.g. 1.2.3.4"
                    : form.record_type === "CNAME"
                    ? "Target hostname"
                    : form.record_type === "HTTPS"
                    ? "Target hostname e.g. cdn.example.com"
                    : form.record_type === "TXT"
                    ? "Text value"
                    : "Value"
                }
                value={form.data}
                onChange={(e) => setForm({ ...form, data: e.target.value })}
                required
              />
            </div>
            <div className="grid grid-cols-2 gap-4">
              <div>
                <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                  TTL (seconds)
                </label>
                <input
                  className="glass-input w-full"
                  type="number"
                  min={600}
                  value={form.ttl ?? 3600}
                  onChange={(e) => setForm({ ...form, ttl: Number(e.target.value) })}
                />
              </div>
              {needsPriority && (
                <div>
                  <label className="block text-sm font-medium text-gray-900 dark:text-gray-300 mb-1">
                    Priority
                  </label>
                  <input
                    className="glass-input w-full"
                    type="number"
                    min={0}
                    placeholder={String(defaultPriority)}
                    value={form.priority ?? ""}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        priority: e.target.value === "" ? undefined : Number(e.target.value),
                      })
                    }
                  />
                </div>
              )}
            </div>
            <div className="flex gap-3">
              <Button type="submit" variant="primary" size="sm" disabled={saving}>
                {saving ? "Saving..." : editState ? "Update Record" : "Add Record"}
              </Button>
              <Button type="button" variant="secondary" size="sm" onClick={closeForm}>
                Cancel
              </Button>
            </div>
          </form>
        </Card>
      )}

      {loading ? (
        <div className="flex justify-center py-10">
          <Spinner />
        </div>
      ) : records.length === 0 ? (
        <Card className="p-8 text-center text-gray-500 dark:text-gray-400">
          No DNS records found for this domain.
        </Card>
      ) : (
        <>
        <SearchInput
          className="max-w-md"
          placeholder="Search type, name or value"
          value={query}
          onChange={(value) => {
            setQuery(value);
            setPage(0);
          }}
        />
        <Card className="overflow-hidden">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-white/10">
                <th className="text-left px-4 py-3 text-xs font-semibold text-gray-500 dark:text-gray-400 uppercase tracking-wide w-16">
                  Type
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-gray-500 dark:text-gray-400 uppercase tracking-wide">
                  Name
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-gray-500 dark:text-gray-400 uppercase tracking-wide">
                  Value
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-gray-500 dark:text-gray-400 uppercase tracking-wide w-20">
                  TTL
                </th>
                <th className="px-4 py-3 w-24" />
              </tr>
            </thead>
            <tbody>
              {pagedRecords.length === 0 && (
                <tr>
                  <td colSpan={5} className="px-4 py-6 text-center text-gray-500 dark:text-gray-400">
                    No records match "{query}".
                  </td>
                </tr>
              )}
              {pagedRecords.map((r, i) => {
                const key = `${r.record_type}:${r.name}:${i}`;
                const isDeleting = deletingKey === `${r.record_type}:${r.name}`;
                return (
                  <tr
                    key={key}
                    className="border-b border-white/5 hover:bg-white/5 transition-colors"
                  >
                    <td className="px-4 py-3">
                      <span className="inline-block px-2 py-0.5 rounded text-xs font-bold bg-indigo-500/20 text-indigo-400">
                        {r.record_type}
                      </span>
                    </td>
                    <td className="px-4 py-3 font-mono text-gray-900 dark:text-gray-200">
                      {r.name}
                    </td>
                    <td className="px-4 py-3 font-mono text-gray-700 dark:text-gray-300 max-w-xs truncate">
                      {r.priority != null ? `[${r.priority}] ` : ""}
                      {r.data}
                    </td>
                    <td className="px-4 py-3 text-gray-500 dark:text-gray-400">{r.ttl ?? "—"}</td>
                    <td className="px-4 py-3">
                      <div className="flex items-center gap-2 justify-end">
                        <Button variant="ghost" size="sm" onClick={() => openEdit(r)}>
                          Edit
                        </Button>
                        <Button
                          variant="danger"
                          size="sm"
                          onClick={() => handleDelete(r)}
                          disabled={isDeleting}
                        >
                          {isDeleting ? "..." : "Delete"}
                        </Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </Card>
        {pageCount > 1 && (
          <div className="flex items-center justify-between text-sm text-gray-500 dark:text-gray-400">
            <span>
              {currentPage * PAGE_SIZE + 1}–
              {Math.min((currentPage + 1) * PAGE_SIZE, filteredRecords.length)} of{" "}
              {filteredRecords.length}
            </span>
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setPage(currentPage - 1)}
                disabled={currentPage === 0}
              >
                ← Prev
              </Button>
              <span>
                Page {currentPage + 1} of {pageCount}
              </span>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setPage(currentPage + 1)}
                disabled={currentPage >= pageCount - 1}
              >
                Next →
              </Button>
            </div>
          </div>
        )}
        </>
      )}
    </div>
  );
}
