# Maintenance

## CI

[`ci.yml`](../.github/workflows/ci.yml) runs on every push to any branch, and on pull requests from forks, once on each runner:

| Architecture | Runner | System |
| --- | --- | --- |
| x64 | `windows-2025` | Windows Server 2025 |
| ARM64 | `windows-11-arm` | Windows 11 |

Each run checks formatting and lints, builds the release exes, reports their sizes in the run summary, keeps each as an artifact, runs the tests, and runs the exes. It runs `capture-test` with each option, and checks that the report states the settings that the option should give, and that wrong command lines are refused. It also fails if an exe needs a Microsoft C or C++ runtime DLL, because each must carry its own (see [ADR 0004](adr/0004-one-portable-unsigned-exe.md)); the runners have those DLLs, so running the exes there would not show it.

Any rustc or clippy warning fails the run, and so do Cargo's lints and unused manifest keys. The clippy lints are set in `Cargo.toml`.

The build directory and downloaded crates are cached until a manifest, `Cargo.lock`, `.cargo/config.toml` or the Rust version changes, or GitHub evicts them after a week unused. This repository's own crates are always rebuilt. The cache is only a speedup: deleting it costs one slower run.

On a fork's pull request, GitHub may wait for a maintainer to approve the run.

The Rust version is `RUST_TOOLCHAIN` in the workflow. Actions are pinned to a commit, with the version in a comment.

## The encoder on the runners

Windows Server does not always include Media Foundation, so it was an open question whether the x64 runner could encode. It can: on 2026-12-01 the encode test passed on both `windows-2025` and `windows-11-arm`, so the encoder tests run on both architectures.

## Audio devices on the runners

Neither runner has any: on 2026-12-01 `capture-test` found no device on `windows-2025` or `windows-11-arm`. CI therefore does not open a stream, and capture is checked by hand (see the [capture test](capture-test.md)).
