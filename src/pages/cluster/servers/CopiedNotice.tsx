import { Notice } from "@/components/infra/bits";

/** Databases that lose one of their copies with a server, and nothing else. */
export function CopiedNotice({ server, claims }: { server: string; claims: string[] }) {
  if (claims.length === 0) return null;
  return <Notice>{`These databases go on with their copies on other servers. They get a new copy in place of the one on ${server}:\n${claims.join("\n")}`}</Notice>;
}
