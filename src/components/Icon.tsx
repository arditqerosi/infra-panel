const ICONS = {
  search: "M20 20l-4.5-4.5M17 11a6 6 0 11-12 0 6 6 0 0112 0z",
  clusters: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9",
  servers:
    "M6.5 4h11A2.5 2.5 0 0120 6.5v2a2.5 2.5 0 01-2.5 2.5h-11A2.5 2.5 0 014 8.5v-2A2.5 2.5 0 016.5 4zM6.5 13h11a2.5 2.5 0 012.5 2.5v2a2.5 2.5 0 01-2.5 2.5h-11A2.5 2.5 0 014 17.5v-2A2.5 2.5 0 016.5 13zM8 7.5h.01M8 16.5h.01",
  dns: "M20.5 12a8.5 8.5 0 11-17 0 8.5 8.5 0 0117 0zM3.5 12h17M12 3.5c4.5 5 4.5 12 0 17c-4.5-5-4.5-12 0-17",
  vpn: "M12 3.5l7 2.5v5.5c0 4.3-2.9 7.6-7 9-4.1-1.4-7-4.7-7-9V6zM9.2 12l2 2 3.6-4",
  git: "M7 8.2v7.6M17 11.2c0 3-4 3-8 4.8M9.2 6a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0zM9.2 18a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0zM19.2 9a2.2 2.2 0 11-4.4 0 2.2 2.2 0 014.4 0z",
  sites: "M3 12h4l3-7 4 14 3-7h4",
  expiry: "M12 7.5V12l3 2M20.5 12a8.5 8.5 0 11-17 0 8.5 8.5 0 0117 0z",
  settings: "M4 7h9M17 7h3M4 17h3M11 17h9M17 7a2 2 0 11-4 0 2 2 0 014 0zM11 17a2 2 0 11-4 0 2 2 0 014 0z",
  moon: "M19.5 14.5A8 8 0 019.5 4.5a8 8 0 1010 10z",
  sun: "M16 12a4 4 0 11-8 0 4 4 0 018 0zM12 3v1.5M12 19.5V21M3 12h1.5M19.5 12H21M5.6 5.6l1 1M17.4 17.4l1 1M5.6 18.4l1-1M17.4 6.6l1-1",
} as const;

export function Icon({ name, className = "h-[18px] w-[18px]" }: { name: keyof typeof ICONS; className?: string }) {
  return (
    <svg aria-hidden="true" className={`shrink-0 ${className}`} fill="none" stroke="currentColor" strokeWidth={1.7} strokeLinecap="round" strokeLinejoin="round" viewBox="0 0 24 24">
      <path d={ICONS[name]} />
    </svg>
  );
}

export type Kind = "clusters" | "servers" | "dns" | "vpn" | "git" | "sites" | "expiry" | "settings";

/** Each kind of thing has its own colour; a status replaces it where the state matters more. */
const TILE = {
  clusters: "bg-cluster/15 text-cluster",
  servers: "bg-server/15 text-server",
  dns: "bg-dns/15 text-dns",
  vpn: "bg-busybg text-busyink",
  git: "bg-git/15 text-git",
  sites: "bg-finebg text-fineink",
  expiry: "bg-warnbg text-warnink",
  settings: "bg-well text-muted",
  fine: "bg-finebg text-fineink",
  bad: "bg-badbg text-badink",
  idle: "bg-well text-muted",
};

interface TileProps {
  name: Kind;
  tone?: "fine" | "bad" | "idle";
  size?: "sm" | "md";
}

export function IconTile({ name, tone, size = "md" }: TileProps) {
  return (
    <span className={`flex shrink-0 items-center justify-center ${size === "sm" ? "h-7 w-7 rounded-xl" : "h-11 w-11 rounded-2xl"} ${TILE[tone ?? name]}`}>
      <Icon name={name} className={size === "sm" ? "h-4 w-4" : "h-6 w-6"} />
    </span>
  );
}
