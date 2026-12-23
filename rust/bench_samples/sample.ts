import { readFile } from "node:fs/promises";

export interface User<T extends object = {}> {
  readonly id: number;
  name?: string;
  meta: T;
}

/** Loads users from disk. */
export async function load(path: string): Promise<User[]> {
  const text = await readFile(path, "utf8");
  const users = JSON.parse(text) as User[];
  return users.filter((u) => u.id > 0 && /^[a-z]+$/i.test(u.name ?? ""));
}

class Store {
  private items = new Map<number, User>();
  add(user: User): void {
    this.items.set(user.id, user);
    console.log(`added ${user.name} (${this.items.size})`);
  }
}
