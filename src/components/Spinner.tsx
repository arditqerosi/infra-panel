interface Props {
  size?: "sm" | "md" | "lg";
  className?: string;
}

const sizeClasses = {
  sm: "w-4 h-4 border-2",
  md: "w-6 h-6 border-2",
  lg: "w-8 h-8 border-4",
};

export function Spinner({ size = "md", className = "" }: Props) {
  return (
    <span
      className={`${sizeClasses[size]} border-indigo-500 border-t-transparent rounded-full animate-spin inline-block ${className}`}
    />
  );
}
