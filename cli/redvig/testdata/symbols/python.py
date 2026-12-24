"""A sample."""
import os.path
import numpy as np
from shop.model import Item, Price as P
from . import store
from ..base import *

LIMIT = 10
first, second = 1, LIMIT
total: int = 0


@register
class Shop(Base, store.Named, metaclass=Meta):
    count = 0
    name: str = "shop"

    def __init__(self, item: Item, *more, size=LIMIT, **options):
        self.item = item
        self.size = size

    @property
    def price(self) -> "P":
        price = self.item.price
        for m in self.more:
            price += m
        return price

    @staticmethod
    async def open(path):
        with open_file(path) as f:
            data = f.read()
        try:
            return [parse(d, strict=True) for d in data if d]
        except ShopError as e:
            log.error(e)

    class Inner:
        deep = 1


def sell(shop: Shop, n=1):
    def later(x):
        return x + n

    total = np.sum([later(i) for i in shop.items])
    key = lambda s: s.price + total
    return sorted(shop.items, key=key)


if LIMIT:
    extra = sell(Shop(None))


def broken(:
    pass


def last():
    return total
