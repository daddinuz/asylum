# Asylum

[![Crates.io](https://img.shields.io/crates/v/asylum.svg)](https://crates.io/crates/asylum)
[![Docs.rs](https://img.shields.io/docsrs/asylum)](https://docs.rs/asylum)
[![License](https://img.shields.io/crates/l/asylum.svg)](https://github.com/daddinuz/asylum/blob/main/LICENSE)

*A safe place for your strings.*

**asylum** is a thread-safe string interner.
It stores each distinct string once per interner and returns pointer-sized, copyable `Symbol` handles.
Symbols from the same interner compare and hash by entry identity in constant time.

## Installation

Asylum requires Rust 1.86 or later.

```toml
[dependencies]
asylum = "0.4"
```

The `global` feature is enabled by default. For scoped interning only, disable default features.

```toml
[dependencies]
asylum = { version = "0.4", default-features = false }
```

Scoped and global interners align each lookup shard to 64 bytes by default to reduce false sharing between locks. Enable the `cache-line-128` Cargo feature for 128-byte alignment and a larger shard array.

```toml
[dependencies]
asylum = { version = "0.4", features = ["cache-line-128"] }
```

## Scoped interning

Use `asylum::with` for dynamic strings that belong to a request, parse, or other bounded workload.
The interner copies each new string into scope-owned storage and frees all entries when the callback returns or unwinds.
Symbols remain valid throughout the callback, even if the input string or interner handle is dropped.
Return owned text if you need to use it outside the callback.

```rust
let name = asylum::with(|interner| {
    let input = String::from("request");
    let first = interner.intern(&input);
    let second = interner.intern("request");

    assert_eq!(first, second);
    assert_eq!(interner.size(), 1);

    first.as_str().to_owned()
});

assert_eq!(name, "request");
```

Scoped interners use eight shards by default.
Use `asylum::with_shards::<N, _>` to choose between 1 and 128 shards for a scope. Smaller shard counts reduce the stack space needed for the inline shard array.
Threads can share the interner by reference within the scope.

## Global interning

The default `global` feature enables a 32-shard interner that retains entries for the life of the program.
When creating an entry, `asylum::intern` copies any `&str` and `asylum::intern_static` borrows the bytes of a `&'static str`.
Whichever function creates the entry determines its storage. Both return the same `Symbol<'static>` for equal text.

```rust
let input = String::from("request");
let name = asylum::intern(&input);
drop(input);

let text: &'static str = name.as_str();
assert_eq!(text, "request");

let keyword = asylum::intern_static("let");
assert_eq!(keyword, asylum::intern("let"));
```

## Symbols and lookup tables

Both interners store copied strings of up to 22 UTF-8 bytes inline in the entry. Longer copies use a separate heap buffer.

To compare text across interners, use `as_str()`. A symbol also compares by contents with a `&str`, `String`, or `&String` on the right of `==`.

The following methods are available on `Interner`. With `global` enabled, the corresponding functions at the crate root operate on the global interner.

- `size()` reports the number of distinct entries in the selected interner.
- `capacity()` reports the number of distinct entries the lookup tables can hold without growing, regardless of which shard receives the next insertions. It is the current size plus the least headroom among the shards. Text storage grows separately.
- `shrink_to_fit()` shrinks the lookup tables around their current entries and preserves all symbols.

## Benchmarks

Run `cargo bench --bench bench` with the `global` feature enabled to compare scoped asylum, global asylum, the asylum 0.3.0 global interner, `ustr`, and owned `String`. Criterion writes a comparison graph for each case, linked from `target/criterion/report/index.html`.

`cold_small` and `hot_small` use 2,048 distinct English words of 3–8 bytes. `cold_long` and `hot_long` use 512 distinct generated strings of 128–256 bytes.

- `cold_small` and `cold_long` time insertion into empty interners. Each batch runs in a fresh process. The timer starts after process startup, interner initialization, and input preparation, and stops before teardown.
- `hot_small` and `hot_long` time repeated lookups against pre-populated interners.
- `hot_contention` runs four threads over the same first 512 English words. Timing starts just before the workers are released and ends when the last worker finishes its final batch. Thread creation and joining are excluded.

Each hot sample starts in a fresh process. Before timing, interners preload only the keys for that case, and global asylum uses `asylum::intern`. The `String` baseline copies the inputs every time. All cases collect results in a vector. Cold cases stop timing before dropping the results. Hot cases include dropping each batch of results.

Each implementation gets 15 samples per case by default. Run a single case with `cargo bench --bench bench -- hot_contention`.

## License

Asylum is licensed under the [MIT License](LICENSE).
