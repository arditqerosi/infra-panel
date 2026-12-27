import { Card } from "@/components/Card";
import type { Domain } from "@/types";

interface DomainListProps {
  domains: Domain[];
  onOpen: (domain: Domain) => void;
}

/** The domains of a provider. */
export function DomainList({ domains, onOpen }: DomainListProps) {
  return (
    <div className="space-y-2">
      {domains.map((d) => (
        <Card
          key={d.name}
          className="px-5 py-4 flex items-center justify-between hover:bg-well transition-colors cursor-pointer"
          onClick={() => onOpen(d)}
        >
          <div className="flex items-center gap-3">
            <div>
              <p className="font-medium text-ink">{d.name}</p>
              {d.expires && (
                <p className="text-xs text-muted">
                  Expires {new Date(d.expires).toLocaleDateString()}
                </p>
              )}
            </div>
          </div>
          <div className="flex items-center gap-3">
            <span
              className={`text-xs px-2 py-0.5 rounded-full font-medium ${
                d.status === "ACTIVE"
                  ? "bg-finebg text-fineink"
                  : "bg-well text-muted"
              }`}
            >
              {d.status}
            </span>
            <span className="text-muted text-sm">→</span>
          </div>
        </Card>
      ))}
    </div>
  );
}
