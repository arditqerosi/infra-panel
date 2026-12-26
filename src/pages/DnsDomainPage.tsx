import { useEffect, useState } from "react";
import { useParams, useLocation, useNavigate } from "react-router-dom";
import { invoke } from "@tauri-apps/api/core";
import { DnsRecord } from "@/types";
import { Button } from "@/components/Button";
import { Card } from "@/components/Card";
import { PageHeader } from "@/components/PageHeader";
import { Select } from "@/components/Select";
import { Spinner } from "@/components/Spinner";
import { SearchInput } from "@/components/SearchInput";
import { TextField } from "@/components/TextField";

const PAGE_SIZE = 25;

const RECORD_TYPES = ["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA", "HTTPS"];

const emptyRecord = (): DnsRecord => ({
  record_type: "A",
  name: "@",
  data: "",
  ttl: 3600,
  priority: undefined,
});

const recordKey = (record: DnsRecord) => record.id ?? `${record.record_type}:${record.name}`;

interface EditState {
  record: DnsRecord;
}

export function DnsDomainPage() {
  const { domain } = useParams<{ domain: string }>();
  const location = useLocation();
  const navigate = useNavigate();
  const state = location.state as { providerId?: string; provider?: string } | null;
  const providerId = state?.providerId ?? "";
  const cloudflare = state?.provider === "cloudflare";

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
  const defaultPriority = form.record_type === "HTTPS" ? (cloudflare ? 1 : 0) : 10;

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
    setEditState({ record });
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
          original: editState.record,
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
    const key = recordKey(record);
    setDeletingKey(key);
    setError(null);
    try {
      await invoke("delete_dns_record", {
        providerId,
        domain,
        original: record,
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
      <PageHeader title={domain} note="DNS records">
        <Button variant="secondary" onClick={() => navigate("/dns")}>
          Back
        </Button>
        <Button onClick={openAdd}>Add record</Button>
      </PageHeader>

      {error && (
        <div className="bg-badbg text-badink px-4 py-3 rounded-xl text-sm">
          {error}
        </div>
      )}

      {showForm && (
        <Card className="p-6">
          <h3 className="text-lg font-semibold text-ink mb-4">
            {editState ? "Edit Record" : "Add Record"}
          </h3>
          <form onSubmit={handleSave} className="space-y-4">
            <div className="grid gap-4 sm:grid-cols-2">
              <div>
                <label className="block text-sm font-medium text-ink mb-1">
                  Type
                </label>
                <Select
                  value={form.record_type}
                  onChange={(record_type) => setForm({ ...form, record_type })}
                  options={RECORD_TYPES.map((t) => ({ value: t, label: t }))}
                />
              </div>
              <div>
                <label className="block text-sm font-medium text-ink mb-1">
                  Name
                </label>
                <TextField
                  mono
                  placeholder="@ or subdomain"
                  value={form.name}
                  onChange={(value) => setForm({ ...form, name: value })}
                  required
                />
              </div>
            </div>
            <div>
              <label className="block text-sm font-medium text-ink mb-1">
                Value
              </label>
              <TextField
                mono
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
                onChange={(value) => setForm({ ...form, data: value })}
                required
              />
            </div>
            <div className="grid gap-4 sm:grid-cols-2">
              <div>
                <label className="block text-sm font-medium text-ink mb-1">
                  TTL (seconds)
                </label>
                <TextField
                  type="number"
                  min={cloudflare ? 1 : 600}
                  hint={cloudflare ? "1 = automatic" : undefined}
                  value={form.ttl ?? 3600}
                  onChange={(value) => setForm({ ...form, ttl: Number(value) })}
                />
              </div>
              {needsPriority && (
                <div>
                  <label className="block text-sm font-medium text-ink mb-1">
                    Priority
                  </label>
                  <TextField
                    type="number"
                    min={0}
                    placeholder={String(defaultPriority)}
                    value={form.priority ?? ""}
                    onChange={(value) =>
                      setForm({
                        ...form,
                        priority: value === "" ? undefined : Number(value),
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
        <Card className="p-8 text-center text-muted">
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
        <Card className="overflow-x-auto">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b border-line">
                <th className="text-left px-4 py-3 text-xs font-semibold text-muted w-16">
                  Type
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-muted">
                  Name
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-muted">
                  Value
                </th>
                <th className="text-left px-4 py-3 text-xs font-semibold text-muted w-20">
                  TTL
                </th>
                <th className="px-4 py-3 w-24" />
              </tr>
            </thead>
            <tbody>
              {pagedRecords.length === 0 && (
                <tr>
                  <td colSpan={5} className="px-4 py-6 text-center text-muted">
                    No records match "{query}".
                  </td>
                </tr>
              )}
              {pagedRecords.map((r, i) => {
                const key = `${r.record_type}:${r.name}:${i}`;
                const isDeleting = deletingKey === recordKey(r);
                return (
                  <tr
                    key={key}
                    className="border-b border-line hover:bg-well transition-colors"
                  >
                    <td className="px-4 py-3">
                      <span className="inline-block px-2 py-0.5 rounded text-xs font-bold bg-soft text-softink">
                        {r.record_type}
                      </span>
                    </td>
                    <td className="px-4 py-3 font-mono text-ink">
                      {r.name}
                    </td>
                    <td className="px-4 py-3 font-mono text-ink max-w-xs truncate">
                      {r.priority != null ? `[${r.priority}] ` : ""}
                      {r.data}
                    </td>
                    <td className="px-4 py-3 text-muted">{cloudflare && r.ttl === 1 ? "auto" : (r.ttl ?? "—")}</td>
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
          <div className="flex flex-wrap items-center justify-between gap-3 text-sm text-muted">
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
