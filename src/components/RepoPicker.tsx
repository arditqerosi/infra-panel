import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useService } from "@/di";
import { GitService } from "@/services/git.service";
import { Button } from "@/components/Button";
import { Pagination } from "@/components/Pagination";
import { SearchInput } from "@/components/SearchInput";
import { Select } from "@/components/Select";
import { Spinner } from "@/components/Spinner";
import { Modal } from "@/components/infra/Modal";
import { Notice } from "@/components/infra/bits";
import { usePaged } from "@/lib/usePaged";
import type { GitAccount, GitRepo } from "@/types";

interface Props {
  onPick: (repo: GitRepo) => void;
}

/** A button that opens the repositories of the saved git accounts. */
export function RepoPicker({ onPick }: Props) {
  const gitService = useService(GitService);
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const [accounts, setAccounts] = useState<GitAccount[] | null>(null);
  const [accountId, setAccountId] = useState("");
  const [repos, setRepos] = useState<GitRepo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const pages = usePaged(repos ?? [], 10);

  useEffect(() => {
    if (!open) return;
    gitService
      .listGitAccounts()
      .then((list) => {
        setAccounts(list);
        setAccountId((current) => current || (list[0]?.id ?? ""));
      })
      .catch((e) => setError(String(e)));
  }, [open]);

  useEffect(() => {
    if (!open || !accountId) return;
    let cancelled = false;
    setRepos(null);
    setError(null);
    gitService
      .listGitRepos(accountId)
      .then((list) => !cancelled && setRepos(list))
      .catch((e) => !cancelled && setError(String(e)));
    return () => {
      cancelled = true;
    };
  }, [open, accountId]);

  return (
    <>
      <Button size="sm" variant="secondary" onClick={() => setOpen(true)}>
        Choose from my repositories
      </Button>
      {open && (
        <Modal title="Choose a repository" onClose={() => setOpen(false)}>
          {accounts?.length === 0 ? (
            <div className="flex flex-col gap-3">
              <p className="text-sm text-muted">No git account is saved yet.</p>
              <Button onClick={() => navigate("/git")}>Add an account</Button>
            </div>
          ) : (
            <div className="flex flex-col gap-3">
              <div className="flex gap-2">
                <Select
                  className="w-48"
                  value={accountId}
                  onChange={setAccountId}
                  options={(accounts ?? []).map((a) => ({ value: a.id, label: `${a.name} (${a.address.replace("https://", "") || a.provider})` }))}
                />
                <SearchInput className="flex-1" placeholder="Search" value={pages.search} onChange={pages.setSearch} />
              </div>
              {error ? (
                <Notice kind="error">{error}</Notice>
              ) : !repos ? (
                <Spinner />
              ) : (
                pages.shown.map((repo) => (
                  <Button
                    key={repo.name}
                    variant="ghost"
                    className="text-left"
                    onClick={() => {
                      onPick(repo);
                      setOpen(false);
                    }}
                  >
                    {repo.name}
                    {repo.private && <span className="ml-2 text-xs opacity-60">private</span>}
                  </Button>
                ))
              )}
              <Pagination {...pages.pager} />
            </div>
          )}
        </Modal>
      )}
    </>
  );
}
