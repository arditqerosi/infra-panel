import { Link } from "react-router-dom";
import { Notice, SectionTitle } from "@/components/infra/bits";
import type { Cluster } from "@/types";

/** The Deploy page of a cluster that has no repository of its own: the way to those of its projects. */
export function ProjectDeploys({ projects }: { projects: Cluster[] }) {
  return (
    <section className="flex flex-col gap-4">
      <SectionTitle>Deploy</SectionTitle>
      <Notice>
        This cluster has no repository path of its own, so its projects are deployed each on their own page. To deploy what they share from here, give the
        cluster a repository path in Settings.
      </Notice>
      <ul className="flex flex-col gap-2">
        {projects.map((project) => (
          <li key={project.id} className="break-words text-sm">
            <Link to={`/clusters/${project.id}/deploy`} className="font-medium text-ink underline">
              Deploy {project.name}
            </Link>
          </li>
        ))}
      </ul>
    </section>
  );
}
