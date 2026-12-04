# Meeting Recorder

A small Windows 11 app to record interviews. "Meeting Recorder" is a working name.

It does not record interviews yet. What exists so far is the part that writes an `.m4a` file, the part that captures sound from Windows, and three command-line programs: `encode-tone`, which shows that the first works, `capture-test`, which finds out how Windows behaves during capture, and `crash-test`, which finds out how much of a recording each way of writing it loses in a crash.

## Try it

CI builds `encode-tone.exe`, `capture-test.exe` and `crash-test.exe` for x64 and ARM64 and keeps them as artifacts for 90 days. To write ten seconds of a 440 Hz tone:

```
encode-tone.exe tone.m4a
```

It replaces `tone.m4a` if the file exists.

To record the microphone and the computer's sound to separate files for a minute, with a report:

```
capture-test.exe 1m
```

Its [usage guide](docs/capture-test.md) explains the options and the report.

To kill writers of a generated two-minute recording with each method, and report what each lets recover:

```
crash-test.exe 2m
```

Its [usage guide](docs/crash-test.md) explains what it measures, and has the results.

## Build

You need Windows 11, [Rust](https://rustup.rs) 1.100 or later, and the Visual Studio C++ build tools.

```
cargo build --release
cargo test
```

## Documentation

- [Capture test](docs/capture-test.md): how to run `capture-test` and read its report
- [Crash test](docs/crash-test.md): how to run `crash-test`, what it found, and which method to use
- [Architecture](docs/architecture.md): how the code is organized
- [Maintenance](docs/maintenance.md): CI and what is known about its runners
- [Decisions](docs/adr): choices that are hard to reverse, and why
