import { useEffect, useState } from "react";
import { useParams, useLocation, useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { DnsService } from "@/services/dns.service";
import { DnsRecord } from "@/types";
import { Notice } from "@/components/infra/bits";
import { Loading } from "@/components/Loading";
import { Button } from "@/components/Button";
import { AuditLog } from "@/components/AuditLog";
import { Card } from "@/components/Card";
import { ConfirmModal } from "@/components/ConfirmModal";
import { PageHeader } from "@/components/PageHeader";
import { SearchInput } from "@/components/SearchInput";
import { DnsRecordForm } from "@/pages/dns/DnsRecordForm";
import { DnsRecordsTable, recordKey } from "@/pages/dns/DnsRecordsTable";

const PAGE_SIZE = 25;

const emptyRecord = (): DnsRecord => ({
  record_type: "A",
  name: "@",
  data: "",
  ttl: 3600,
  priority: undefined,
});

interface EditState {
  record: DnsRecord;
}

export function DnsDomainPage() {
  const dnsService = useService(DnsService);
  const { domain } = useParams<{ domain: string }>();
  const location = useLocation();
  const navigate = useNavigate();
  const state = location.state as { providerId?: string; provider?: string } | null;
  const providerId = state?.providerId ?? "";
  const provider = state?.provider ?? "";
  const cloudflare = provider === "cloudflare";

  const [records, setRecords] = useState<DnsRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [showForm, setShowForm] = useState(false);
  const [editState, setEditState] = useState<EditState | null>(null);
  const [form, setForm] = useState<DnsRecord>(emptyRecord());
  const [saving, setSaving] = useState(false);
  const [deletingKey, setDeletingKey] = useState<string | null>(null);
  const [showHistory, setShowHistory] = useState(false);
  const [askDelete, setAskDelete] = useState<DnsRecord | null>(null);

  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);

  const needsPriority = ["MX", "SRV", "HTTPS"].includes(form.record_type);
  // GoDaddy only accepts HTTPS records in AliasMode (priority 0).
  const defaultPriority = form.record_type === "HTTPS" ? (provider === "godaddy" ? 0 : 1) : 10;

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
      const list = await dnsService.listRecords(providerId, domain!);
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

  async function handleSave() {
    setSaving(true);
    setError(null);
    const record: DnsRecord = {
      ...form,
      priority: needsPriority ? form.priority ?? defaultPriority : undefined,
    };
    try {
      if (editState) {
        await dnsService.updateRecord(providerId, domain!, editState.record, record);
      } else {
        await dnsService.addRecord(providerId, domain!, record);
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
      await dnsService.deleteRecord(providerId, domain!, record);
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
        <Button variant="secondary" active={showHistory} onClick={() => setShowHistory(!showHistory)}>
          History
        </Button>
        <Button onClick={openAdd}>Add record</Button>
      </PageHeader>

      {error && <Notice kind="error">{error}</Notice>}

      {showForm && (
        <DnsRecordForm
          form={form}
          editing={!!editState}
          provider={provider}
          needsPriority={needsPriority}
          defaultPriority={defaultPriority}
          saving={saving}
          onChange={setForm}
          onSubmit={handleSave}
          onCancel={closeForm}
        />
      )}

      {showHistory && (
        <Card className="p-6">
          {/* Read again when the records were. */}
          <AuditLog key={String(loading)} scopeId={domain!} />
        </Card>
      )}

      {loading ? (
        <Loading />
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
        <DnsRecordsTable
          records={pagedRecords}
          query={query}
          cloudflare={cloudflare}
          deletingKey={deletingKey}
          onEdit={openEdit}
          onDelete={setAskDelete}
        />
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

      {askDelete && (
        <ConfirmModal
          open
          danger
          title={`Delete ${askDelete.record_type} ${askDelete.name} of ${domain}?`}
          message={`Its value is ${askDelete.data}. This cannot be undone.`}
          confirmText="Delete"
          onConfirm={() => {
            handleDelete(askDelete);
            setAskDelete(null);
          }}
          onCancel={() => setAskDelete(null)}
        />
      )}
    </div>
  );
}
