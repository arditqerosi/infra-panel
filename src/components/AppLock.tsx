import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { IBackend, useService } from "@/di";
import { AppService } from "@/services/app.service";
import { Button } from "@/components/Button";
import { Logo } from "@/components/Logo";

/** Often enough for a lock after one minute. */
const TELL_EVERY = 15_000;

/**
 * Covers the app while it is locked. The backend refuses every command then; this only hides
 * what is on the screen. The page stays loaded below, so that nothing typed is lost.
 */
export function AppLock({ onOpen }: { onOpen: (loadAgain: boolean) => void }) {
  const backend = useService(IBackend);
  const appService = useService(AppService);
  const [locked, setLocked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fromStart = useRef(false);
  const cover = useRef<HTMLDivElement>(null);

  useEffect(() => {
    appService.lockState().then((state) => {
      fromStart.current = state.locked;
      setLocked(state.locked);
    }).catch(() => {});
    const unlisten = backend.listen("app-locked", () => setLocked(true));
    return () => {
      unlisten.then((stop) => stop());
    };
  }, []);

  // The backend counts the time; it only needs to know that somebody is here.
  useEffect(() => {
    if (locked) return;
    let told = 0;
    const active = () => {
      if (Date.now() - told < TELL_EVERY) return;
      told = Date.now();
      appService.lockActivity().catch(() => {});
    };
    const events = ["pointerdown", "pointermove", "keydown", "wheel"] as const;
    events.forEach((name) => window.addEventListener(name, active, { passive: true, capture: true }));
    return () => events.forEach((name) => window.removeEventListener(name, active, { capture: true }));
  }, [locked]);

  // Also what other dialogs put beside the page must not take the keyboard.
  useEffect(() => {
    if (!locked) return;
    const covered = [...document.body.children].filter((element) => element !== cover.current && !element.hasAttribute("inert"));
    covered.forEach((element) => element.setAttribute("inert", ""));
    return () => covered.forEach((element) => element.removeAttribute("inert"));
  }, [locked]);

  const unlock = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      await appService.unlockApp();
      setLocked(false);
      onOpen(fromStart.current);
      fromStart.current = false;
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [onOpen]);

  if (!locked) return null;
  return createPortal(
    <div ref={cover} role="dialog" aria-modal="true" aria-label="Locked" className="fixed inset-0 z-[100] flex flex-col items-center justify-center gap-5 bg-ground">
      <Logo />
      <p className="text-lg font-semibold text-ink">Deployment is locked</p>
      <Button autoFocus loading={busy} onClick={unlock}>
        Unlock
      </Button>
      {error && <p className="max-w-sm text-center text-sm text-badink">{error}</p>}
    </div>,
    document.body,
  );
}
