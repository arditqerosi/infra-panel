interface Props {
  className?: string;
}

export function Logo({ className = "h-7 w-7" }: Props) {
  return (
    <svg aria-hidden="true" className={`shrink-0 ${className}`} viewBox="8 8 48 48" fill="none">
      <path d="M15 14v36M31 14a18 18 0 0 1 0 36" stroke="var(--accent)" strokeWidth={10} strokeLinecap="round" />
      <circle cx="32" cy="32" r="6" fill="var(--warn)" />
    </svg>
  );
}
