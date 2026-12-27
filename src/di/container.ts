export type Token<T> = abstract new (...args: never[]) => T;

type Dependencies = readonly Token<unknown>[];

const dependencies = new WeakMap<Token<unknown>, Dependencies>();

/** Marks a class that the container may make, and names what its constructor takes, in order. */
export function Injectable(needs: Dependencies = []) {
  return (target: Token<unknown>): void => {
    dependencies.set(target, needs);
  };
}

/**
 * Makes each service once and keeps it: components rely on a service, and on its methods, being
 * the same at every render. Services are found by their class and not by its name, because names
 * are shortened in a production build and two can then be equal.
 */
export class Container {
  private readonly factories = new Map<Token<unknown>, () => unknown>();
  private readonly made = new Map<Token<unknown>, unknown>();

  /** Says what stands behind an abstract class, or replaces a service in a test. */
  register<T>(token: Token<T>, factory: () => T): void {
    this.factories.set(token, factory);
    this.made.delete(token);
  }

  resolve<T>(token: Token<T>): T {
    if (!this.made.has(token)) this.made.set(token, this.make(token));
    return this.made.get(token) as T;
  }

  private make(token: Token<unknown>): unknown {
    const factory = this.factories.get(token);
    if (factory) return factory();
    const needs = dependencies.get(token);
    if (!needs) throw new Error(`${token.name} is not registered and not marked as @Injectable.`);
    const Service = token as unknown as new (...args: unknown[]) => unknown;
    return new Service(...needs.map((need) => this.resolve(need)));
  }
}
