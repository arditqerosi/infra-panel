import { ReactNode } from "react";

interface Props {
  children: ReactNode;
  className?: string;
  onClick?: () => void;
  /** A section straight on the page's sheet, with no border of its own. */
  flat?: boolean;
}

export function Card({ children, className = "", onClick, flat = false }: Props) {
  const look = flat ? "" : "bg-sheet border border-line rounded-3xl";
  return (
    <div
      className={`${look} ${onClick ? "cursor-pointer transition-colors duration-200 hover:border-fine" : ""} ${className}`}
      onClick={onClick}
    >
      {children}
    </div>
  );
}
