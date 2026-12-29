import { Steps } from "@/components/Steps";

const STEPS = ["Servers", "Check", "Confirm", "Install"];

/** How far the creation of a cluster is. */
export function CreateSteps({ current }: { current: number }) {
  return <Steps names={STEPS} current={current} />;
}
