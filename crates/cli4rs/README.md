# cli4rs

Declares the commands of a Rust program with a macro, on top of clap.

The package is `cli4rs`; the library is called `cli`:

```rust
cli::command! {
    name: "app",
    help: "An example",
    exec: run,
}
```

Work in progress; not published.
