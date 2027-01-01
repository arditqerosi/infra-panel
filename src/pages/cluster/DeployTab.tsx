import { ConfirmModal, Spinner } from "@/components";
import { Notice } from "@/components/infra/bits";
import { VersionPreviewModal } from "@/components/infra/VersionPreviewModal";
import { deploysInProjects } from "@/lib/clusterProjects";
import { useCluster } from "@/pages/cluster/ClusterLayout";
import { ConfirmContinue } from "@/pages/cluster/deploy/ConfirmContinue";
import { ConfirmRun } from "@/pages/cluster/deploy/ConfirmRun";
import { DeployLockNotice } from "@/pages/cluster/deploy/DeployLockNotice";
import { ManagedNotice } from "@/pages/cluster/deploy/ManagedNotice";
import { PlannedNotice } from "@/pages/cluster/deploy/PlannedNotice";
import { ProjectDeploys } from "@/pages/cluster/deploy/ProjectDeploys";
import { RunCard } from "@/pages/cluster/deploy/RunCard";
import { RunHistory } from "@/pages/cluster/deploy/RunHistory";
import { SelectedVersion } from "@/pages/cluster/deploy/SelectedVersion";
import { useDeploy } from "@/pages/cluster/deploy/useDeploy";
import { VersionsCard } from "@/pages/cluster/deploy/VersionsCard";

export function DeployTab() {
  const { cluster, projects, live, profile, profileError } = useCluster();
  const pipeline = profile?.profile.pipeline;
  const deploy = useDeploy(cluster, profile);
  const { ask, detail, running, selected, versions } = deploy;

  // The menu leaves this page out then, but the menu bar and an old link still lead here.
  if (deploysInProjects(cluster, projects)) return <ProjectDeploys projects={projects} />;
  if (profileError) return <Notice kind="warning">Deploys need the stack's profile: {profileError}</Notice>;
  if (!profile) return <Spinner />;
  if (!pipeline) return <Notice>The profile has no pipeline, so there is nothing to deploy from here.</Notice>;

  const currentIndex = versions?.findIndex((v) => v.current) ?? -1;
  const selectedIndex = selected && versions ? versions.findIndex((v) => v.id === selected.id) : -1;
  // The list is newest first: a version below the current one is older.
  const isRollback = currentIndex >= 0 && selectedIndex > currentIndex;
  const canWrite = !cluster.read_only;

  return (
    <div className="flex flex-col gap-10">
      <ManagedNotice workloads={live.snapshot?.workloads ?? []} />
      {deploy.lock && <DeployLockNotice lock={deploy.lock} canRelease={canWrite && !running} onRelease={() => deploy.setConfirmUnlock(true)} />}
      {deploy.error && <Notice kind="error">{deploy.error}</Notice>}
      {deploy.planned && <PlannedNotice planned={deploy.planned} versions={versions} onCancel={deploy.cancelPlanned} />}
      {detail && (
        <RunCard
          detail={detail}
          running={running}
          canWrite={canWrite}
          liveLines={deploy.liveLines}
          openStep={deploy.openStep}
          logBox={deploy.logBox}
          onOpenStep={deploy.setOpenStep}
          onStop={() => deploy.stop(detail.run.id)}
          onClose={() => deploy.setDetail(null)}
          onRunStep={(stepId) => deploy.start(detail.run.version, "step", stepId)}
          onContinue={() => deploy.setAskContinue(detail)}
        />
      )}
      <VersionsCard
        listed={!!profile.profile.versions}
        versions={versions}
        error={deploy.versionsError}
        pages={deploy.versionPages}
        selected={selected}
        onSelect={deploy.setSelected}
        onReload={deploy.loadVersions}
      >
        {selected && (
          <SelectedVersion
            selected={selected}
            checks={deploy.checks}
            checksError={deploy.checksError}
            registry={deploy.registry}
            isRollback={isRollback}
            running={running}
            canWrite={canWrite}
            onRegistry={deploy.setRegistry}
            onSaveRegistry={deploy.saveRegistry}
            onPreview={() => deploy.setPreview(true)}
            onRun={(skipImageCheck) => deploy.setAsk({ version: selected, kind: isRollback ? "rollback" : "deploy", skipImageCheck })}
          />
        )}
      </VersionsCard>
      <RunHistory
        runs={deploy.runs}
        total={deploy.runTotal}
        page={deploy.runPage}
        search={deploy.runSearch}
        onSearch={deploy.searchRuns}
        onPage={deploy.loadRuns}
        onOpen={deploy.follow}
      />

      {deploy.preview && deploy.selected && (
        <VersionPreviewModal
          clusterId={cluster.id}
          version={deploy.selected}
          kind={isRollback ? "rollback" : "deploy"}
          canPlan={canWrite}
          onClose={() => deploy.setPreview(false)}
          onPlanned={() => {
            deploy.setPreview(false);
            deploy.loadPlanned();
          }}
        />
      )}
      {ask && (
        <ConfirmRun
          ask={ask}
          cluster={cluster}
          steps={pipeline.steps}
          onConfirm={() => {
            deploy.start(ask.version.id, ask.kind, undefined, ask.skipImageCheck);
            deploy.setAsk(null);
          }}
          onCancel={() => deploy.setAsk(null)}
        />
      )}
      {deploy.askContinue && (
        <ConfirmContinue
          detail={deploy.askContinue}
          cluster={cluster}
          onConfirm={() => {
            deploy.continueRun(deploy.askContinue!.run);
            deploy.setAskContinue(null);
          }}
          onCancel={() => deploy.setAskContinue(null)}
        />
      )}
      <ConfirmModal
        open={deploy.confirmUnlock}
        danger
        title="Release the deploy lock by force?"
        message={`Only do this when ${deploy.lock?.holder ?? "its holder"} is certainly not deploying any more. Two deploys at once can leave the cluster half on each version.`}
        confirmText="Release"
        onConfirm={() => {
          deploy.setConfirmUnlock(false);
          deploy.releaseLock();
        }}
        onCancel={() => deploy.setConfirmUnlock(false)}
      />
    </div>
  );
}
