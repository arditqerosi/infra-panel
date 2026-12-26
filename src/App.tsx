import { useCallback, useState } from "react";
import { BrowserRouter } from "react-router-dom";
import "@/App.css";
import { AppLock } from "@/components/AppLock";
import { MainLayout } from "@/layouts/MainLayout";
import { Routers } from "@/routes/routes";

function App() {
  /** Counted up after the lock of the start, when nothing could be loaded yet. */
  const [opened, setOpened] = useState(0);
  const onOpen = useCallback((loadAgain: boolean) => {
    if (loadAgain) setOpened((count) => count + 1);
  }, []);
  return (
    <BrowserRouter>
      <AppLock onOpen={onOpen} />
      <MainLayout key={opened} child={<Routers />} />
    </BrowserRouter>
  );
}

export default App;
