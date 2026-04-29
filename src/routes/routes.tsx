import { Routes, Route, Navigate } from "react-router-dom";
import { ServersPage, AddServerPage, ServerDetailPage, EditServerPage } from "@/pages";

export function Routers() {
  return (
    <Routes>
      <Route path="/" element={<Navigate to="/servers" replace />} />
      <Route path="/servers" element={<ServersPage />} />
      <Route path="/servers/add" element={<AddServerPage />} />
      <Route path="/servers/:id" element={<ServerDetailPage />} />
      <Route path="/servers/:id/edit" element={<EditServerPage />} />
    </Routes>
  );
}
