import { useState } from "react";
import { Button } from "@/components/Button";
import { CodeArea } from "@/components/CodeArea";
import { Tabs } from "@/components/Tabs";

// Both name their code by its content: in March 2026 attackers moved the tags of trivy-action and
// published other images. Looked up at github.com/aquasecurity/trivy-action (tag v0.36.0) and at
// Docker Hub and ghcr.io (0.77.0).
const STEPS = {
  github: `# After the step that builds the image
- name: Scan the image
  uses: aquasecurity/trivy-action@ed142fd0673e97e23eac54620cfb913e5ce36c25 # v0.36.0
  with:
    version: v0.77.0
    image-ref: my-app:\${{ github.sha }}
    severity: HIGH,CRITICAL
    ignore-unfixed: true
    exit-code: "1"
`,
  gitlab: `# In a stage after the one that pushes the image
scan-image:
  stage: test
  image:
    # 0.77.0
    name: aquasec/trivy@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36
    entrypoint: [""]
  variables:
    TRIVY_USERNAME: $CI_REGISTRY_USER
    TRIVY_PASSWORD: $CI_REGISTRY_PASSWORD
    TRIVY_AUTH_URL: $CI_REGISTRY
  script:
    - trivy image --severity HIGH,CRITICAL --ignore-unfixed --exit-code 1 "$CI_REGISTRY_IMAGE:$CI_COMMIT_SHA"
`,
};

const TABS = [
  ["github", "GitHub Actions"],
  ["gitlab", "GitLab CI"],
] as const;

export function ScanStep() {
  const [host, setHost] = useState<keyof typeof STEPS>("github");
  const [copied, setCopied] = useState<string | null>(null);

  return (
    <section className="flex flex-col gap-3">
      <p className="text-sm text-muted">
        Fails the run when the image has a known serious vulnerability that an update fixes. Put in the name of your own
        image. Trivy is pinned to one exact version, so change the version and the pin together.
      </p>
      <div className="flex flex-wrap items-center gap-3">
        <Tabs tabs={TABS} value={host} onChange={setHost} />
        <Button
          size="sm"
          variant="secondary"
          onClick={() => navigator.clipboard.writeText(STEPS[host]).then(() => setCopied(host)).catch(() => setCopied(null))}
        >
          {copied === host ? "Copied" : "Copy"}
        </Button>
      </div>
      <CodeArea value={STEPS[host]} className="h-80" />
    </section>
  );
}
