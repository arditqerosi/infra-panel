import { Routes, Route, Navigate } from "react-router-dom";
import {
  ServersPage,
  AddServerPage,
  ServerDetailPage,
  EditServerPage,
  EditProjectPage,
  DnsPage,
  DnsDomainPage,
  ExpiryPage,
  VpnPage,
  GatewayWizard,
  ConnectPage,
  DomainAddPage,
  DomainPage,
  IngressAddPage,
  WebsitesPage,
  GitAccountsPage,
  SettingsPage,
  ClustersPage,
  ClusterFormPage,
  CreateClusterPage,
  ClusterSetupPage,
  ClusterLayout,
  OutageTab,
  OverviewTab,
  WorkloadsTab,
  MetricsTab,
  AlertsTab,
  DeployTab,
  TunnelsTab,
  VolumesTab,
  SecurityTab,
  ConfigTab,
  PackagesTab,
  PackageDetail,
  InstallPackage,
  UpdatePackage,
  PackagesFile,
  SecretsTab,
  GitopsTab,
  PreviewsTab,
  PreviewSetupPage,
  PreviewCreatePage,
  PreviewDetailPage,
  PreviewRemovePage,
  DataTab,
  TerminalTab,
  AuditTab,
} from "@/pages";

export function Routers() {
  return (
    <Routes>
      <Route path="/" element={<Navigate to="/servers" replace />} />
      <Route path="/servers" element={<ServersPage />} />
      <Route path="/servers/add" element={<AddServerPage />} />
      <Route path="/servers/:id" element={<ServerDetailPage />} />
      <Route path="/servers/:id/edit" element={<EditServerPage />} />
      <Route path="/servers/:id/projects/:projectId/edit" element={<EditProjectPage />} />
      <Route path="/clusters" element={<ClustersPage />} />
      <Route path="/clusters/add" element={<ClusterFormPage />} />
      <Route path="/clusters/create" element={<CreateClusterPage />} />
      <Route path="/clusters/setup/:id" element={<ClusterSetupPage />} />
      <Route path="/clusters/:id/edit" element={<ClusterFormPage />} />
      <Route path="/clusters/:ownerId/projects/add" element={<ClusterFormPage />} />
      <Route path="/clusters/:id" element={<ClusterLayout />}>
        <Route index element={<OverviewTab />} />
        <Route path="workloads" element={<WorkloadsTab />} />
        <Route path="metrics" element={<MetricsTab />} />
        <Route path="volumes" element={<VolumesTab />} />
        <Route path="alerts" element={<AlertsTab />} />
        <Route path="outage" element={<OutageTab />} />
        <Route path="security" element={<SecurityTab />} />
        <Route path="deploy" element={<DeployTab />} />
        <Route path="tunnels" element={<TunnelsTab />} />
        <Route path="config" element={<ConfigTab />} />
        <Route path="packages" element={<PackagesTab />} />
        <Route path="packages/install" element={<InstallPackage />} />
        <Route path="packages/file" element={<PackagesFile />} />
        <Route path="packages/:namespace/:name" element={<PackageDetail />} />
        <Route path="packages/:namespace/:name/update" element={<UpdatePackage />} />
        <Route path="secrets" element={<SecretsTab />} />
        <Route path="gitops" element={<GitopsTab />} />
        <Route path="previews" element={<PreviewsTab />} />
        <Route path="previews/setup" element={<PreviewSetupPage />} />
        <Route path="previews/new" element={<PreviewCreatePage />} />
        <Route path="previews/copy/:namespace" element={<PreviewDetailPage />} />
        <Route path="previews/copy/:namespace/remove" element={<PreviewRemovePage />} />
        <Route path="data" element={<DataTab />} />
        <Route path="terminal" element={<TerminalTab />} />
        <Route path="audit" element={<AuditTab />} />
      </Route>
      <Route path="/git" element={<GitAccountsPage />} />
      <Route path="/vpn" element={<VpnPage />} />
      <Route path="/vpn/add" element={<GatewayWizard />} />
      <Route path="/vpn/connect" element={<ConnectPage />} />
      <Route path="/vpn/domains/add" element={<DomainAddPage />} />
      <Route path="/vpn/domains/add-ingress" element={<IngressAddPage />} />
      <Route path="/vpn/domains/:id" element={<DomainPage />} />
      <Route path="/websites" element={<WebsitesPage />} />
      <Route path="/expiry" element={<ExpiryPage />} />
      <Route path="/settings" element={<SettingsPage />} />
      <Route path="/dns" element={<DnsPage />} />
      <Route path="/dns/:domain" element={<DnsDomainPage />} />
    </Routes>
  );
}
