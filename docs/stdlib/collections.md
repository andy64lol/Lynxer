# collections

Native-backed collection types for Lynxer (C++ runtime backend + Lynx struct wrappers).

## Types

- `HashMap` — ordered map (deterministic iteration order, backed by `std::map`) keyed by string/int key forms.
- `HashSet` — ordered set (deterministic iteration order, backed by `std::set`) of string/int values.
- `VecDeque` — double-ended queue (`std::deque`).
- `BinaryHeap` — min-heap (`priority_queue`, int64).
- `LinkedList` — doubly-linked list (`std::list`).

## Usage

```lynx
fn main() {
    import("collections");

    any m = collections.hashMapNew();
    m.put("a", 1);
    println(m.get("a"));
    println(m.has("a"));

    // int-key support (generic key extension)
    m.putIntKey(42, 7);
    println(m.getIntKey(42));

    any s = collections.hashSetNew();
    s.addInt(10);
    println(s.hasInt(10));

    any q = collections.vecDequeNew();
    q.pushBack(1);
    q.pushFront(0);
    println(q.popFront());

    return 0;
}
```

## Iteration

`HashMap` keys can be iterated with the minimal iterator helper:

```lynx
any it = collections.hashMapIter(m);
while (it.hasNext()) {
    println(it.next());
}
```

## Custom hashing / equality

Keys are explicit strings, so callers can control hashing/equality by choosing the key.
Helpers:

- `collections.collectionKey(kind, value)` -> `"kind:value"`
- `collections.collectionHashInt(value)` -> `"i:<value>"`

## Notes

- Public API is exposed by `lynxer/stdlib/collections.lynx`.
- Native backend: `lynxer/stdlib/collections_rt.cpp` (exported as `collections_rt.so`).
- `HashMap`/`HashSet` support string keys and int-key helpers (`putIntKey/getIntKey/hasIntKey/deleteIntKey`, `addInt/hasInt/deleteInt`).
- Map/set iteration order is deterministic (sorted key order).
