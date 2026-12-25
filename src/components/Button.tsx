import { ButtonHTMLAttributes, ReactNode } from "react";

// `plain` has no look of its own (a tab's close mark, an icon): the caller's className decides.
type Variant = "primary" | "secondary" | "danger" | "ghost" | "plain";
type Size = "sm" | "md" | "lg" | "icon" | "dot";

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
  loading?: boolean;
  active?: boolean;
  icon?: ReactNode;
  children?: ReactNode;
}

const variantClasses: Record<Variant, string> = {
  primary: "bg-accent text-onaccent hover:opacity-90",
  secondary: "bg-well text-ink hover:bg-soft hover:text-softink",
  danger: "bg-badbg text-badink hover:opacity-80",
  ghost: "field hover:bg-soft hover:text-softink",
  plain: "",
};

const activeClasses = "bg-accent text-onaccent hover:opacity-90";

const sizeClasses: Record<Size, string> = {
  sm: "px-3.5 py-1.5 text-xs",
  md: "px-5 py-2 text-sm",
  lg: "px-6 py-3 text-sm",
  icon: "p-2",
  dot: "w-3 h-3 p-0",
};

export function Button({
  variant = "primary",
  size = "md",
  loading = false,
  active = false,
  icon,
  children,
  className = "",
  disabled,
  type = "button",
  ...props
}: Props) {
  const baseClasses = `${size === "dot" ? "rounded-full" : variant === "plain" ? "" : "rounded-full"} font-medium transition-[background-color,color,opacity] duration-200 disabled:opacity-50 disabled:cursor-not-allowed`;
  const variantClass = size === "dot" ? "" : (active ? activeClasses : variantClasses[variant]);
  const sizeClass = variant === "plain" ? "" : sizeClasses[size];

  return (
    <button
      type={type}
      className={`${baseClasses} ${variantClass} ${sizeClass} ${className}`}
      disabled={disabled || loading}
      {...props}
    >
      {loading ? (
        <span className="flex items-center justify-center gap-2">
          <span className="w-4 h-4 border-2 border-current border-t-transparent rounded-full animate-spin" />
          {children}
        </span>
      ) : icon && !children ? (
        icon
      ) : icon ? (
        <span className="flex items-center gap-2">
          {icon}
          {children}
        </span>
      ) : (
        children
      )}
    </button>
  );
}
