/* What the query of a language must find; java.txt is the result. */
package org.example.shop;

import java.util.List;
import java.util.function.*;
import static org.example.Util.check;
import static org.example.Names.*;

@Service("a { b")
@Deprecated
public class Shop<T extends Item> extends Base<T> implements Store, Comparable<Shop> {
    private static final int LIMIT = 10, REST = Limits.REST;
    @Inject protected List<Item> items;

    public Shop(List<Item> items) throws ShopError {
        this.items = items;
    }

    @Override
    @SuppressWarnings({"unchecked", "x"})
    public <R> R visit(Function<Item, R> f, int... more) {
        Item first = items.get(0);
        outer:
        for (Item item : items) {
            if (item instanceof Sale sale && sale.open()) break outer;
            check(item);
        }
        items.forEach(i -> i.touch(LIMIT));
        items.forEach(Item::touch);
        try (Lock lock = first.lock()) {
            lock.hold();
        } catch (ShopError | Fault e) {
            report(e);
        }
        Runnable later = new Runnable() {
            private int count;
            public void run() { count++; items.clear(); }
        };
        return f.apply(first);
    }

    abstract int size();

    enum Color implements Named {
        RED, @Old GREEN { void paint() {} };
        int rank;
    }

    record Point(int x, int y) {
        Point { check(x); }
    }

    @interface Mark {
        String value() default NONE;
    }
}

interface Named { String NAME = "n"; default String name() { return NAME; } }
