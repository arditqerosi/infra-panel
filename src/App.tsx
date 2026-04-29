import { BrowserRouter } from "react-router-dom";
import "@/App.css";
import { MainLayout } from "@/layouts/MainLayout";
import { Routers } from "@/routes/routes";

function App() {
  return (
    <BrowserRouter>
      <MainLayout child={<Routers />} />
    </BrowserRouter>
  );
}

export default App;
