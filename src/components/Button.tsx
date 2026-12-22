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
  primary: "bg-indigo-500 hover:bg-indigo-600 text-white shadow-lg",
  secondary: "bg-gray-100 dark:bg-gray-700 hover:bg-gray-200 dark:hover:bg-gray-600 text-gray-700 dark:text-gray-200",
  danger: "bg-red-100 dark:bg-red-900/30 hover:bg-red-200 dark:hover:bg-red-900/50 text-red-600 dark:text-red-400",
  ghost: "glass-input text-gray-700 dark:text-gray-300 hover:bg-white/10",
  plain: "",
};

const activeClasses = "bg-indigo-500 text-white shadow-lg hover:bg-indigo-600";

const sizeClasses: Record<Size, string> = {
  sm: "px-3 py-1.5 text-xs",
  md: "px-4 py-2 text-sm",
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
  const baseClasses = `${size === "dot" ? "rounded-full" : variant === "plain" ? "" : "rounded-xl"} font-medium transition-all disabled:opacity-50 disabled:cursor-not-allowed`;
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
