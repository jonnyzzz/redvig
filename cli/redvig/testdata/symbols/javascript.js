// A sample.
import React, { useState as state, Item } from './model/item.js';
import * as store from '../store';
const { join, sep: separator } = require('path');
export { helper } from './helper';

export const LIMIT = 10, REST = LIMIT;
let count = 0;

export default class Shop extends store.Base {
  #secret = 1;
  static size = LIMIT;
  constructor(items, ...more) {
    super(items);
    this.items = items;
  }
  async sell(item, { price, tax = 0 }) {
    const total = price + tax + count;
    for (const i of this.items) {
      this.#check(i, total);
    }
    try {
      return await store.save(new Item(total));
    } catch (e) {
      console.log(e);
    }
  }
  #check(i) { return i.price > this.#secret; }
  get name() { return join('a', separator); }
}

function open(path) {
  const later = (x) => x + path;
  return later(LIMIT);
}

export const close = async (shop) => {
  await shop.close();
};
const handlers = {
  start: function (e) { open(e); },
  stop: () => count,
  open,
};
Shop.create = function (items) { return new Shop(items); };
Shop.prototype.clear = function () { count = 0; };
module.exports.extra = () => handlers;

const View = ({ items }) => <Item list={items} onOpen={open} />;

function broken( {
}

function* last() { yield import('./lazy'); }
