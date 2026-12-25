// A sample.
import React, { useState as state, type Item } from './model/item.js';
import * as store from '../store';
import fs = require('fs');
export { helper } from './helper';

export const LIMIT: number = 10, REST = LIMIT;

@Component({ selector: LIMIT })
export default class Shop<T extends Item> extends store.Base<T> implements Closeable, store.Named {
  #secret = 1;
  static readonly size: number = LIMIT;
  @Input() name?: string;
  constructor(private items: T[], readonly till: Till, count: number, ...more: T[]) {
    super(items);
  }
  sell(item: T): void;
  sell(item: T, { price }: { price: number }): void;
  async sell(item: T, options?: Options) {
    const total = options.price + this.items.length;
    if (total) { const inner = total; }
    return await store.save<T>(new Item(total));
  }
  private check = (i: Item): i is T => i.price! > this.#secret;
  get first(): T { return this.items[0] as T; }
}

export abstract class Base { abstract open(path: string): Promise<void>; }

export interface Closeable extends Named, Generic<Item> {
  readonly closed: boolean;
  close(shop: Shop<Item>): void;
  (call: number): string;
  [key: string]: unknown;
}

export type Options = { price: number; tax?: Tax } & Rest;
type Handler<K> = (event: K) => Promise<Item[]>;
type Shape = { kind: 'round' | 'flat' };
export const enum Color { Red, Green = 2 }

namespace Tools.Inner {
  export const hammer = 1;
  export function hit(what: typeof hammer) { return what; }
}
declare module 'shop-lib' {
  export function sale(name: string): Color;
  let open: boolean;
}
declare global { interface Window { shop: Shop<Item>; } }

export const close = async (shop: Shop<Item>) => {
  await shop.close();
};
const handlers = { start: function (e: Event) { close(e); }, stop: () => REST };
function broken( {
}

export function last<T>(x: T): x is T { return Color.Red === x; }
