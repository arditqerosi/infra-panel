import { ReactNode } from "react";
import { BackUpVolumes } from "@/components/BackUpVolumes";
import { CodeArea } from "@/components/CodeArea";
import { CommandBlock } from "@/components/CommandBlock";
import { CopyButton } from "@/components/CopyButton";
import { Notice } from "@/components/infra/bits";
import type { CopiedData, PostgresSteps } from "@/types";

function Step({ number, title, children }: { number: number; title: string; children: ReactNode }) {
  return (
    <li className="flex flex-col gap-2 border-t border-line pt-4">
      <h4 className="font-semibold text-ink">
        {number}. {title}
      </h4>
      {children}
    </li>
  );
}

function nowText({ ready, wanted, on, state }: CopiedData): string {
  const where = on.length > 0 ? `, on ${on.join(", ")}` : "";
  return ready >= wanted ? `The new database is there: ${ready} copies${where}.` : `The new database is starting: ${ready} of ${wanted} copies${where}.${state ? ` It says: ${state}` : ""}`;
}

function OperatorStep({ operator, install, scale }: PostgresSteps) {
  if (!operator) {
    return (
      <>
        <p className="text-sm text-muted">Run this once. The second line starts a second copy of the operator: with one, a database can be away for 6 minutes instead of about 2.</p>
        <CommandBlock>{install}</CommandBlock>
      </>
    );
  }
  if (operator.copies > 1) return <p className="text-sm text-muted">{`It is there, with ${operator.copies} copies.`}</p>;
  return (
    <>
      <p className="text-sm text-muted">It is there, with one copy. If that one dies together with the main copy of the database, the database is away for about 6 minutes. With a second one it is about 2:</p>
      <CommandBlock>{scale}</CommandBlock>
    </>
  );
}

/** From one PostgreSQL to three that copy each other. The person does each step. */
export function PostgresGuide({ clusterId, claims, steps }: { clusterId: string; claims: string[]; steps: PostgresSteps }) {
  const { problems, changes, notes, lines, host, secret, now } = steps;
  return (
    <>
      {problems.length > 0 && <Notice kind="error">{`Solve this first:\n${problems.join("\n")}`}</Notice>}
      {changes.length > 0 && <Notice kind="warning">{`This will be different:\n${changes.join("\n")}`}</Notice>}
      {notes.length > 0 && <Notice kind="warning">{notes.join("\n")}</Notice>}
      <ol className="flex flex-col gap-5">
        <Step number={1} title="Back up the database">
          <BackUpVolumes clusterId={clusterId} claims={claims} />
        </Step>
        <Step number={2} title="The operator that looks after the copies">
          <OperatorStep {...steps} />
        </Step>
        <Step number={3} title="Stop the apps that write, then deploy the new database">
          <p className="text-sm text-muted">
            Add these lines to your repository and deploy them. The new database reads everything from the old one, once. What the apps write to the old one after that does not come along.
          </p>
          <CodeArea value={lines} className="h-80" />
          <div className="self-end">
            <CopyButton text={lines} />
          </div>
          {now && <Notice kind={now.ready >= now.wanted ? "info" : "warning"}>{nowText(now)}</Notice>}
        </Step>
        <Step number={4} title="Point the apps to the new database, and start them">
          <p className="text-sm text-muted">
            Host <span className="font-mono text-ink">{host}</span>, user and password from the secret <span className="font-mono text-ink">{secret}</span> (keys username and password). The password is a new one.
          </p>
          <p className="text-sm text-muted">Keep the old database until you are sure.</p>
        </Step>
      </ol>
      <Notice>Copies are not a backup: a table deleted by mistake is deleted in all three. Keep your schedule.</Notice>
    </>
  );
}
