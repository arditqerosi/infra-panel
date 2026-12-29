/** How far a wizard is. `current` counts from 0; the number of names means that all are done. */
export function Steps({ names, current }: { names: readonly string[]; current: number }) {
  return (
    <ol className="mb-8 grid grid-cols-2 gap-2.5 sm:auto-cols-fr sm:grid-flow-col sm:grid-cols-none">
      {names.map((name, index) => (
        <li key={name} aria-current={index === current ? "step" : undefined} className={`rounded-2xl p-4 ${index === current ? "bg-soft text-softink" : "bg-well text-ink"}`}>
          <span className={`block h-2.5 rounded-full ${index < current ? "bg-accent" : index === current ? "bg-busy" : "bg-line"}`} />
          <span className="mt-3 block text-sm font-semibold">{name}</span>
          <span className="mt-1 block text-xs">{index < current ? "Done" : index === current ? "You are here" : "Next"}</span>
        </li>
      ))}
    </ol>
  );
}
