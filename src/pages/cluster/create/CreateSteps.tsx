const STEPS = ["Servers", "Check", "Confirm", "Install"];

/** How far the creation of a cluster is. */
export function CreateSteps({ current }: { current: number }) {
  return (
    <ol className="mb-8 grid grid-cols-2 gap-2.5 sm:grid-cols-4">
      {STEPS.map((name, index) => (
        <li key={name} aria-current={index === current ? "step" : undefined} className={`rounded-2xl p-4 ${index === current ? "bg-soft text-softink" : "bg-well text-ink"}`}>
          <span className={`block h-2.5 rounded-full ${index < current ? "bg-accent" : index === current ? "bg-busy" : "bg-line"}`} />
          <span className="mt-3 block text-sm font-semibold">{name}</span>
          <span className="mt-1 block text-xs">{index < current ? "Done" : index === current ? "You are here" : "Next"}</span>
        </li>
      ))}
    </ol>
  );
}
