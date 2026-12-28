# collections

Native-backed collection types for Lynxer (C++ runtime backend + Lynx struct wrappers).

## Types

- `HashMap` — real hash table (`unordered_map`) keyed by string.
- `HashSet` — real hash set (`unordered_set`) of strings.
- `VecDeque` — real double-ended queue (`std::deque`).
- `BinaryHeap` — real min-heap (`priority_queue`, int64).
- `LinkedList` — real doubly-linked list (`std::list`).

## Usage

```lynx
fn main() {
    import("collections");

    any m = collections.hashMapNew();
    m.put("a", 1);
    println(m.get("a"));
    println(m.has("a"));

    any q = collections.vecDequeNew();
    q.pushBack(1);
    q.pushFront(0);
    println(q.popFront());

    return 0;
}
```

## Notes

- The public API is exposed by `lynxer/stdlib/collections.lynx` as struct wrappers.
- The underlying data structures are implemented natively in `lynxer/stdlib/collections_rt.cpp` (exported as `collections_rt.so`).
- `HashMap`/`HashSet` use string keys/values for lookups; typed getters/setters are provided for common cases (int/str).
