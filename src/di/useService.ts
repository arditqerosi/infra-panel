import { createContext, useContext } from "react";
import { IBackend, TauriBackend } from "@/di/backend";
import { Container, type Token } from "@/di/container";

const container = new Container();
container.register(IBackend, () => new TauriBackend());

const ContainerContext = createContext(container);

/** Only tests need it: around a component, with a container that has other services. */
export const ContainerProvider = ContainerContext.Provider;

export function useService<T>(token: Token<T>): T {
  return useContext(ContainerContext).resolve(token);
}
