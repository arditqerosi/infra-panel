import type { ReactNode } from "react";
import { HelmProgramNotice } from "@/pages/cluster/packages/HelmProgramNotice";
import { SubPage } from "@/pages/cluster/SubPage";

interface Props {
  title: string;
  about?: ReactNode;
  /** Under `packages/`; without it the list of packages. */
  back?: string;
  children: ReactNode;
}

/** A page that changes packages. A read-only cluster shows only why it cannot. */
export function PackagePage({ back = "", children, ...page }: Props) {
  return (
    <SubPage back={`packages${back}`} readOnly="This cluster is read-only here, so its packages cannot be changed." {...page}>
      <HelmProgramNotice />
      {children}
    </SubPage>
  );
}
