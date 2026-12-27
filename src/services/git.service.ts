import { IBackend, Injectable } from "@/di";
import type { GitAccount, GitRepo } from "@/types";

/** Accounts at Git hosts. */
@Injectable([IBackend])
export class GitService {
  constructor(private readonly backend: IBackend) {}

  readonly listGitAccounts = () => this.backend.call<GitAccount[]>("list_git_accounts");
  readonly addGitAccount = (provider: string, login: string, address: string, token: string) =>
    this.backend.call<GitAccount>("add_git_account", { provider, login, address, token });
  readonly deleteGitAccount = (id: string) => this.backend.call<void>("delete_git_account", { id });
  readonly listGitRepos = (accountId: string) => this.backend.call<GitRepo[]>("list_git_repos", { accountId });
}
