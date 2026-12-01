# Meeting Recorder

A small Windows 11 app to record interviews. "Meeting Recorder" is a working name.

It does not record anything yet. What exists so far is the part that writes an `.m4a` file, and `encode-tone`, a command-line program that shows it working.

## Try it

CI builds `encode-tone.exe` for x64 and ARM64 and keeps them as artifacts for 90 days. To write ten seconds of a 440 Hz tone:

```
encode-tone.exe tone.m4a
```

It replaces `tone.m4a` if the file exists.

## Build

You need Windows 11, [Rust](https://rustup.rs) 1.100 or later, and the Visual Studio C++ build tools.

```
cargo build --release
cargo test
```

## Documentation

- [Architecture](docs/architecture.md): how the code is organized
- [Maintenance](docs/maintenance.md): CI and what is known about its runners
- [Decisions](docs/adr): choices that are hard to reverse, and why
