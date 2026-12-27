import { Card } from "@/components/Card";
import { Spinner } from "@/components/Spinner";

/** In place of a screen or a list that is still loading. */
export function Loading() {
  return (
    <Card className="p-12 text-center">
      <Spinner size="lg" />
    </Card>
  );
}
