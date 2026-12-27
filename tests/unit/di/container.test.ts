import { describe, expect, it } from "vitest";
import { Container, IBackend, Injectable } from "@/di";

class FakeBackend extends IBackend {
  calls: [string, Record<string, unknown> | undefined][] = [];
  async call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    this.calls.push([command, args]);
    return "answer" as T;
  }
  async listen(): Promise<() => void> {
    return () => {};
  }
}

@Injectable([IBackend])
class Orders {
  constructor(private readonly backend: IBackend) {}
  list = (id: string) => this.backend.call<string>("list_orders", { id });
}

@Injectable([Orders])
class Shop {
  constructor(readonly orders: Orders) {}
}

function containerWith(backend: IBackend): Container {
  const container = new Container();
  container.register(IBackend, () => backend);
  return container;
}

describe("Container", () => {
  it("gives a service what it needs, and what that needs", async () => {
    const backend = new FakeBackend();
    expect(await containerWith(backend).resolve(Shop).orders.list("7")).toBe("answer");
    expect(backend.calls).toEqual([["list_orders", { id: "7" }]]);
  });

  it("makes each service once, so that references stay the same between renders", () => {
    const container = containerWith(new FakeBackend());
    expect(container.resolve(Orders)).toBe(container.resolve(Orders));
    expect(container.resolve(Shop).orders).toBe(container.resolve(Orders));
  });

  it("keeps a method working when it is passed on alone", async () => {
    const { list } = containerWith(new FakeBackend()).resolve(Orders);
    expect(await list("1")).toBe("answer");
  });

  it("tells two classes of the same name apart", () => {
    const [A, B] = ["a", "b"].map((value) => {
      class Same {
        value = value;
      }
      Injectable()(Same);
      return Same;
    });
    const container = new Container();
    expect([container.resolve(A).value, container.resolve(B).value]).toEqual(["a", "b"]);
  });

  it("says which class is missing", () => {
    class Forgotten {}
    expect(() => new Container().resolve(Forgotten)).toThrow("Forgotten is not registered");
  });
});
