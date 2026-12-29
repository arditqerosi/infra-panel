import { Steps } from "@/components/Steps";

export const GatewaySteps = ({ current }: { current: number }) => <Steps names={["Server", "Check", "Confirm", "Install", "This computer"]} current={current} />;
