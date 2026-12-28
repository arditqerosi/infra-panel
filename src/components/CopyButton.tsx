import { useState } from "react";
import { Button } from "@/components/Button";

/** Puts a text on the clipboard. It says "Copied" only for the text that is there. */
export function CopyButton({ text, children = "Copy" }: { text: string; children?: string }) {
  const [copied, setCopied] = useState<string | null>(null);
  return (
    <Button size="sm" variant="secondary" onClick={() => navigator.clipboard.writeText(text).then(() => setCopied(text)).catch(() => setCopied(null))}>
      {copied === text ? "Copied" : children}
    </Button>
  );
}
