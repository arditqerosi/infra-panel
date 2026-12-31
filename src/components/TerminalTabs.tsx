import { useState } from "react";
import { InteractiveTerminal, type ShellSource } from "@/components/InteractiveTerminal";
import { Button } from "@/components/Button";

interface Props {
  serverId?: string;
  /** A shell that is not the server's own: how each tab starts it. */
  shellFor?: (sessionId: string) => ShellSource;
  /** Connects the first tab and writes this command there. The person starts it. */
  typed?: string;
}

interface Session {
  id: string;
  label: string;
}

function newSession(label: string): Session {
  return { id: crypto.randomUUID(), label };
}

export function TerminalTabs({ serverId, shellFor, typed }: Props) {
  const [sessions, setSessions] = useState<Session[]>(() => [newSession("Session 1")]);
  const [activeId, setActiveId] = useState<string>(() => sessions[0]?.id);
  const [firstId] = useState(activeId);
  const [counter, setCounter] = useState(1);

  function addSession() {
    const next = counter + 1;
    const session = newSession(`Session ${next}`);
    setCounter(next);
    setSessions((prev) => [...prev, session]);
    setActiveId(session.id);
  }

  function closeSession(id: string) {
    setSessions((prev) => {
      const remaining = prev.filter((s) => s.id !== id);
      if (id === activeId && remaining.length > 0) {
        setActiveId(remaining[remaining.length - 1].id);
      }
      return remaining;
    });
  }

  return (
    <div>
      <div className="flex items-center gap-1 mb-2 overflow-x-auto">
        {sessions.map((s) => (
          <div
            key={s.id}
            onClick={() => setActiveId(s.id)}
            className={`group flex items-center gap-2 px-3 py-1.5 rounded-full cursor-pointer text-sm whitespace-nowrap transition-colors ${
              s.id === activeId
                ? "bg-well text-ink"
                : "text-muted hover:bg-well"
            }`}
          >
            <span>{s.label}</span>
            {sessions.length > 1 && (
              <Button
                variant="plain"
                onClick={(e) => {
                  e.stopPropagation();
                  closeSession(s.id);
                }}
                className="opacity-50 hover:opacity-100 hover:text-badink"
                title="Close session"
              >
                ✕
              </Button>
            )}
          </div>
        ))}
        <Button
          variant="plain"
          onClick={addSession}
          className="px-2.5 py-1.5 rounded-full text-muted hover:bg-well hover:text-ink text-lg leading-none"
          title="New session"
        >
          +
        </Button>
      </div>

      {sessions.map((s) => (
        <div key={s.id} style={{ display: s.id === activeId ? "block" : "none" }}>
          <InteractiveTerminal
            serverId={serverId}
            shell={shellFor?.(s.id)}
            sessionId={s.id}
            active={s.id === activeId}
            typed={s.id === firstId ? typed : undefined}
          />
        </div>
      ))}
    </div>
  );
}
