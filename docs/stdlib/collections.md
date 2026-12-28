# collections

Pure-Lynx collection types built on structs.

## Import

```lynx
import("collections");
```

## Types / constructors

- `hashMapNew() -> HashMap` (`put/get/has/remove/size`)
- `hashSetNew() -> HashSet` (`add/has/remove/size`)
- `vecDequeNew() -> VecDeque` (`pushBack/pushFront/popBack/popFront/peekFront/peekBack/size`)
- `binaryHeapNew() -> BinaryHeap` (min-heap: `push/pop/peek/size`)
- `linkedListNew() -> LinkedList` (`pushBack/pushFront/popBack/popFront/get/size`)

## Example

```lynx
fn setup(){ import("collections"); }
fn main(){
    any m = collections.hashMapNew();
    m.put("a", 1);
    println(m.get("a"));
}
```
