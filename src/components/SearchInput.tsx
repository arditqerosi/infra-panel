interface Props {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  className?: string;
}

export function SearchInput({ value, onChange, placeholder = "Search", className = "" }: Props) {
  return (
    <div className={`relative ${className}`}>
      <img
        src="/search.svg"
        alt=""
        aria-hidden="true"
        className="pointer-events-none absolute z-10 left-4 top-1/2 h-5 w-5 -translate-y-1/2 opacity-80"
      />
      <input
        type="text"
        className="glass-input w-full rounded-full py-2.5 pl-11 pr-10 text-sm placeholder:text-gray-400 focus:outline-none"
        placeholder={placeholder}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      {value && (
        <button
          type="button"
          aria-label="Clear search"
          onClick={() => onChange("")}
          className="absolute z-10 right-3 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-full text-gray-400 transition-colors hover:bg-white/10 hover:text-gray-200"
        >
          ×
        </button>
      )}
    </div>
  );
}
