//! What is known of the JDK: the types that hold others, and which of them their methods give and take.

#[derive(Clone, Copy, PartialEq)]
pub enum Jdk {
    Collection,
    Map,
    Entry,
    Stream,
    Optional,
    Iterator,
    /// `Supplier`, `AtomicReference`, `Future`: one value.
    Holder,
    Class,
    /// `Consumer`, `Predicate`: takes the first of its `<…>`.
    Takes,
    /// `BiFunction`: takes the first two.
    TakesTwo,
    /// `Comparator`: takes the first, twice.
    TakesSame,
}

/// The type of what a method gives.
pub enum Gives {
    Arg(usize),
    Same,
    Of(Jdk, &'static [usize]),
    /// The same one of what its argument gives.
    Mapped,
    /// What its argument gives.
    Flat,
    Collected,
    /// A collection of the entries of a map.
    Entries,
}

/// Types of `java.lang`, which no file has to import.
pub const LANG: [&str; 27] = [
    "Object", "String", "CharSequence", "StringBuilder", "StringBuffer", "Integer", "Long", "Short", "Byte", "Character", "Boolean", "Double", "Float",
    "Number", "Math", "System", "Thread", "Throwable", "Exception", "RuntimeException", "Error", "Class", "ClassLoader", "Iterable", "Enum", "Void", "Process",
];

/// Those of them that nothing can extend.
pub const FINAL: [&str; 15] = [
    "String", "StringBuilder", "StringBuffer", "Integer", "Long", "Short", "Byte", "Character", "Boolean", "Double", "Float", "Math", "System", "Void", "StackTraceElement",
];

pub fn of(path: &str) -> Option<Jdk> {
    let (package, name) = path.strip_prefix("java.")?.split_once('.')?;
    Some(match (package, name) {
        ("lang", "Iterable") => Jdk::Collection,
        ("lang", "Class") => Jdk::Class,
        ("lang", "ThreadLocal" | "ref.WeakReference" | "ref.SoftReference" | "ref.Reference") => Jdk::Holder,
        ("util", "Map.Entry" | "AbstractMap.SimpleEntry" | "AbstractMap.SimpleImmutableEntry") => Jdk::Entry,
        ("util", "Optional") => Jdk::Optional,
        ("util", "Iterator" | "ListIterator") => Jdk::Iterator,
        ("util", "Comparator") => Jdk::TakesSame,
        ("util", "stream.Stream") => Jdk::Stream,
        ("util", "Collection" | "List" | "Set" | "SequencedCollection" | "SortedSet" | "NavigableSet" | "Queue" | "Deque" | "AbstractCollection" | "AbstractList" | "AbstractSet") => Jdk::Collection,
        ("util", "ArrayList" | "LinkedList" | "HashSet" | "LinkedHashSet" | "TreeSet" | "ArrayDeque" | "PriorityQueue" | "Vector" | "Stack") => Jdk::Collection,
        ("util", "concurrent.CopyOnWriteArrayList" | "concurrent.CopyOnWriteArraySet" | "concurrent.ConcurrentLinkedQueue" | "concurrent.ConcurrentLinkedDeque") => Jdk::Collection,
        ("util", "concurrent.BlockingQueue" | "concurrent.BlockingDeque" | "concurrent.LinkedBlockingQueue" | "concurrent.ArrayBlockingQueue" | "concurrent.LinkedBlockingDeque") => Jdk::Collection,
        ("util", "Map" | "SortedMap" | "NavigableMap" | "AbstractMap" | "HashMap" | "LinkedHashMap" | "TreeMap" | "IdentityHashMap" | "WeakHashMap" | "EnumMap") => Jdk::Map,
        ("util", "concurrent.ConcurrentMap" | "concurrent.ConcurrentHashMap" | "concurrent.ConcurrentSkipListMap") => Jdk::Map,
        ("util", "function.Supplier" | "concurrent.Callable" | "concurrent.Future" | "concurrent.CompletableFuture" | "concurrent.atomic.AtomicReference") => Jdk::Holder,
        ("util", "function.Consumer" | "function.Function" | "function.Predicate" | "function.UnaryOperator") => Jdk::Takes,
        ("util", "function.ToIntFunction" | "function.ToLongFunction" | "function.ToDoubleFunction") => Jdk::Takes,
        ("util", "function.BinaryOperator") => Jdk::TakesSame,
        ("util", "function.BiConsumer" | "function.BiFunction" | "function.BiPredicate") => Jdk::TakesTwo,
        _ => return None,
    })
}

/// What a static method of the JDK gives.
pub enum Makes {
    /// One that holds its arguments.
    Of(Jdk),
    /// The type of its argument.
    Same,
    /// A stream of what the array has.
    Elements,
}

pub fn makes(object: &[u8], name: &[u8]) -> Option<Makes> {
    Some(match (object, name) {
        (b"List" | b"Set", b"of") | (b"Arrays", b"asList") | (b"Collections", b"singletonList" | b"singleton") => Makes::Of(Jdk::Collection),
        (b"Arrays", b"stream") => Makes::Elements,
        (b"Stream", b"of" | b"ofNullable") => Makes::Of(Jdk::Stream),
        (b"Optional", b"of" | b"ofNullable") => Makes::Of(Jdk::Optional),
        (b"List" | b"Set", b"copyOf") | (b"Collections", b"unmodifiableList" | b"unmodifiableSet" | b"unmodifiableCollection" | b"unmodifiableMap") => Makes::Same,
        _ => return None,
    })
}

/// Which parameter of a lambda at this place among the arguments of `Collectors.toMap` is what the stream holds.
pub fn collects(object: &[u8], name: &[u8], at: usize) -> Option<usize> {
    match (object, name) {
        (b"Collectors", b"toMap" | b"toUnmodifiableMap" | b"toConcurrentMap") if at < 2 => Some(0),
        (b"Collectors", b"groupingBy" | b"partitioningBy" | b"mapping" | b"filtering" | b"flatMapping") if at == 0 => Some(0),
        (b"Comparator", b"comparing" | b"comparingInt" | b"comparingLong" | b"comparingDouble") if at == 0 => Some(0),
        _ => None,
    }
}

impl Jdk {
    /// Which one of its `<…>` the parameter of a lambda for it is.
    pub fn given(self, index: usize) -> Option<usize> {
        match self {
            Jdk::Takes if index == 0 => Some(0),
            Jdk::TakesTwo if index < 2 => Some(index),
            Jdk::TakesSame if index < 2 => Some(0),
            _ => None,
        }
    }

    /// Which one of its `<…>` the parameter of a lambda is that is argument `at` of the `n` of a method.
    pub fn takes(self, name: &[u8], at: usize, n: usize, index: usize) -> Option<usize> {
        match (self, name) {
            (Jdk::Collection, b"forEach" | b"removeIf" | b"replaceAll") if n == 1 && index == 0 => Some(0),
            (Jdk::Collection, b"sort") if n == 1 => Some(0),
            (Jdk::Map, b"forEach" | b"replaceAll") if n == 1 => Some(index),
            (Jdk::Map, b"computeIfAbsent") if at == 1 && index == 0 => Some(0),
            (Jdk::Map, b"computeIfPresent" | b"compute") if at == 1 => Some(index),
            (Jdk::Map, b"merge") if at == 2 => Some(1),
            (Jdk::Stream, b"filter" | b"map" | b"flatMap" | b"mapToInt" | b"mapToLong" | b"mapToDouble" | b"mapToObj" | b"peek") if index == 0 => Some(0),
            (Jdk::Stream, b"anyMatch" | b"allMatch" | b"noneMatch" | b"forEach" | b"forEachOrdered" | b"takeWhile" | b"dropWhile") if index == 0 => Some(0),
            (Jdk::Stream, b"sorted" | b"min" | b"max") => Some(0),
            (Jdk::Stream, b"reduce") if n < 3 => Some(0),
            (Jdk::Optional, b"filter" | b"map" | b"flatMap" | b"ifPresent") if index == 0 => Some(0),
            (Jdk::Optional, b"ifPresentOrElse") if at == 0 && index == 0 => Some(0),
            (Jdk::Iterator, b"forEachRemaining") if index == 0 => Some(0),
            _ => None,
        }
    }

    pub fn gives(self, name: &[u8], n: usize) -> Option<Gives> {
        use Gives::*;
        Some(match (self, name, n) {
            (Jdk::Collection, b"stream" | b"parallelStream", 0) => Of(Jdk::Stream, &[0]),
            (Jdk::Collection, b"iterator" | b"descendingIterator", 0) | (Jdk::Collection, b"listIterator", _) => Of(Jdk::Iterator, &[0]),
            (Jdk::Collection, b"get" | b"elementAt" | b"floor" | b"ceiling" | b"higher" | b"lower", 1) => Arg(0),
            (Jdk::Collection, b"getFirst" | b"getLast" | b"first" | b"last" | b"removeFirst" | b"removeLast" | b"remove" | b"pop" | b"element" | b"take", 0) => Arg(0),
            (Jdk::Collection, b"peek" | b"peekFirst" | b"peekLast" | b"poll" | b"pollFirst" | b"pollLast", _) => Arg(0),
            (Jdk::Collection, b"subList" | b"reversed", _) => Same,
            (Jdk::Map, b"get", 1) | (Jdk::Map, b"getOrDefault" | b"put" | b"putIfAbsent" | b"computeIfAbsent" | b"computeIfPresent" | b"compute", 2) => Arg(1),
            (Jdk::Map, b"remove", 1) | (Jdk::Map, b"merge", 3) => Arg(1),
            (Jdk::Map, b"values", 0) => Of(Jdk::Collection, &[1]),
            (Jdk::Map, b"keySet" | b"navigableKeySet", 0) => Of(Jdk::Collection, &[0]),
            (Jdk::Map, b"entrySet", 0) => Entries,
            (Jdk::Map, b"firstKey" | b"lastKey", 0) => Arg(0),
            (Jdk::Map, b"firstEntry" | b"lastEntry" | b"pollFirstEntry" | b"pollLastEntry", 0) => Of(Jdk::Entry, &[0, 1]),
            (Jdk::Map, b"floorEntry" | b"ceilingEntry" | b"higherEntry" | b"lowerEntry", 1) => Of(Jdk::Entry, &[0, 1]),
            (Jdk::Entry, b"getKey", 0) => Arg(0),
            (Jdk::Entry, b"getValue", 0) => Arg(1),
            (Jdk::Stream, b"filter" | b"sorted" | b"distinct" | b"limit" | b"skip" | b"peek" | b"parallel" | b"sequential" | b"unordered" | b"onClose" | b"takeWhile" | b"dropWhile", _) => Same,
            (Jdk::Stream, b"findFirst" | b"findAny", 0) | (Jdk::Stream, b"min" | b"max" | b"reduce", 1) => Of(Jdk::Optional, &[0]),
            (Jdk::Stream, b"reduce", 2) => Arg(0),
            (Jdk::Stream, b"toList", 0) => Of(Jdk::Collection, &[0]),
            (Jdk::Stream, b"iterator", 0) => Of(Jdk::Iterator, &[0]),
            (Jdk::Stream, b"collect", 1) => Collected,
            (Jdk::Stream | Jdk::Optional, b"map", 1) => Mapped,
            (Jdk::Stream | Jdk::Optional, b"flatMap", 1) => Flat,
            (Jdk::Optional, b"get" | b"orElseThrow", _) | (Jdk::Optional, b"orElse" | b"orElseGet", 1) => Arg(0),
            (Jdk::Optional, b"filter" | b"or", 1) => Same,
            (Jdk::Optional, b"stream", 0) => Of(Jdk::Stream, &[0]),
            (Jdk::Iterator, b"next" | b"previous", 0) => Arg(0),
            (Jdk::Holder, b"get" | b"call" | b"join" | b"getNow" | b"resultNow" | b"getAndSet", _) => Arg(0),
            (Jdk::Class, b"cast" | b"newInstance", _) => Arg(0),
            _ => return None,
        })
    }
}
